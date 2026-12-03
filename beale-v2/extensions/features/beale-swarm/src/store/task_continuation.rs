//! Durable handoff from one completed worker assignment to its next turn.
use super::*;
use beale_contracts::{
    agent_state::{Ending, LoopState, Phase},
    runner::Assignment,
    swarm::tasks::{Attempt, AttemptStatus, TaskStatus},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_task_continuations(
 source_assignment_id TEXT PRIMARY KEY,
 run_id TEXT NOT NULL, agent_id TEXT NOT NULL,
 attempt_id TEXT NOT NULL, next_assignment_id TEXT NOT NULL UNIQUE,
 request_sha256 TEXT NOT NULL, document TEXT NOT NULL CHECK(json_valid(document)));
DROP TRIGGER IF EXISTS swarm_task_attempt_identity;
CREATE TRIGGER swarm_task_attempt_identity BEFORE UPDATE ON swarm_task_attempts
 WHEN NEW.id<>OLD.id OR NEW.workspace_id<>OLD.workspace_id OR NEW.task_id<>OLD.task_id
 OR NEW.run_id<>OLD.run_id OR NEW.agent_id<>OLD.agent_id
 OR (NEW.assignment_id<>OLD.assignment_id AND NOT EXISTS(
   SELECT 1 FROM swarm_task_continuations c WHERE c.source_assignment_id=OLD.assignment_id
   AND c.next_assignment_id=NEW.assignment_id AND c.attempt_id=OLD.id
   AND c.run_id=OLD.run_id AND c.agent_id=OLD.agent_id))
 OR json_extract(NEW.document,'$.spec') IS NOT json_extract(OLD.document,'$.spec')
 OR json_extract(NEW.document,'$.task_revision') IS NOT json_extract(OLD.document,'$.task_revision')
 BEGIN SELECT RAISE(ABORT,'task attempt identity and plan are immutable'); END;
";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerContinuation {
    pub run_id: String,
    pub agent_id: String,
    pub attempt_id: String,
    pub source_assignment_id: String,
    pub next_assignment_id: String,
}

impl Store {
    /// A completed segment remains immutable. The successor assignment intent,
    /// current member identity, attempt and conversation commit in one transaction.
    pub fn continue_task_worker(
        &self,
        run_id: &str,
        agent_id: &str,
        expected_revision: u64,
        source: &Assignment,
        feedback: &str,
    ) -> Result<WorkerContinuation> {
        ensure!(
            identifier(run_id) && identifier(agent_id) && identifier(&source.lease.assignment_id),
            "invalid continuation identity"
        );
        ensure!(
            !feedback.trim().is_empty() && feedback.len() <= 16_384 && !feedback.contains('\0'),
            "invalid continuation feedback"
        );
        let request_sha256 = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(
                run_id,
                agent_id,
                expected_revision,
                &source.lease.assignment_id,
                feedback
            ))?)
        );
        self.db.with_connection(|db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let prior: Option<(String, String)> = tx.query_row(
                "SELECT request_sha256,document FROM swarm_task_continuations WHERE source_assignment_id=?1",
                [&source.lease.assignment_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            if let Some((old, document)) = prior {
                ensure!(old == request_sha256, "continuation identity conflict");
                return Ok(serde_json::from_str(&document)?);
            }
            let mut run = read(&tx, run_id)?;
            ensure!(run.revision == expected_revision, "Swarm revision conflict");
            let worker = run.agent(agent_id).context("worker is outside run")?;
            ensure!(worker.assignment_id == source.lease.assignment_id
                && worker.status == AgentStatus::Completed && !worker.cancel_requested
                && worker.outcome.as_ref().is_some_and(|o| o.ending == Ending::Answer),
                "worker has no completed answer to continue");
            ensure!(source.workspace_id == run.workspace_id && source.session_id == run.session_id
                && source.agent_id == agent_id && source.lease.assignment_id == worker.assignment_id,
                "source assignment ownership changed");
            let Phase::Done {answer, ending: Ending::Answer, ..} = &source.checkpoint.state.phase else {
                anyhow::bail!("source checkpoint has no completed answer");
            };
            let saved: (String, bool) = tx.query_row(
                "SELECT document,completed FROM runner_assignments WHERE id=?1",
                [&source.lease.assignment_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            ensure!(saved.1 && serde_json::from_str::<Assignment>(&saved.0)? == *source,
                "source assignment is not the canonical completed checkpoint");
            let unresolved: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM runner_operations WHERE assignment_id=?1 AND state IN ('running','executing','indeterminate'))",[&source.lease.assignment_id],|r| r.get(0))?;
            ensure!(!unresolved, "source execution is unresolved");
            let document: String = tx.query_row(
                "SELECT document FROM swarm_task_attempts WHERE run_id=?1 AND agent_id=?2 AND assignment_id=?3",
                params![run_id, agent_id, source.lease.assignment_id], |r| r.get(0))?;
            let mut attempt: Attempt = serde_json::from_str(&document)?;
            let task = crate::tasks::read(&tx, &run.workspace_id, &attempt.task_id)?;
            ensure!(attempt.status == AttemptStatus::Completed && task.status == TaskStatus::Blocked
                && task_tools::decision(&tx, &task.id)?.is_none(),
                "task is not awaiting further work");
            let assessor_id: Option<String> = tx.query_row(
                "SELECT assessor_agent_id FROM swarm_task_assessors WHERE source_assignment_id=?1 ORDER BY ordinal DESC LIMIT 1",
                [&source.lease.assignment_id], |r| r.get(0)).optional()?;
            if let Some(assessor_id) = assessor_id {
                let assessor = run.agent(&assessor_id).context("task assessor missing")?;
                ensure!(assessor.status == AgentStatus::Completed
                    && assessor.outcome.as_ref().is_some_and(|outcome| outcome.ending == Ending::Answer),
                    "task assessor has not completed");
            }
            let raw_config: String = tx.query_row(
                "SELECT host_config FROM swarm_runs WHERE id=?1", [run_id], |r| r.get(0))?;
            let mut config: Value = serde_json::from_str(&raw_config)?;
            ensure!(config.get("root").is_some() && config.get("profile").is_some(),
                "missing host assignment template");
            let mut input = source.checkpoint.state.input.clone();
            input.push(json!({"role":"assistant","content":answer}));
            input.push(json!({"role":"user","content":feedback}));
            ensure!(serde_json::to_vec(&input)?.len() <= 16 * 1024 * 1024,
                "continuation context exceeds runner limit");
            let mut next = source.clone();
            next.lease.assignment_id = Uuid::new_v4().to_string();
            next.lease_expires_at_ms = 0;
            next.runner_id = "pending-allocation".into();
            next.turn_number = next.turn_number.checked_add(1).context("turn number overflow")?;
            next.checkpoint.revision = 0;
            next.checkpoint.state = LoopState::new(source.checkpoint.state.format, input);
            next.checkpoint.state.phase = Phase::Infer {
                operation_id: format!("initial-{}", next.lease.assignment_id),
            };
            let result = WorkerContinuation {
                run_id: run_id.into(),
                agent_id: agent_id.into(),
                attempt_id: attempt.id.clone(),
                source_assignment_id: source.lease.assignment_id.clone(),
                next_assignment_id: next.lease.assignment_id.clone(),
            };
            config["continuations"][agent_id] = serde_json::to_value(&next)?;
            tx.execute("INSERT INTO swarm_task_continuations VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![source.lease.assignment_id,run_id,agent_id,attempt.id,
                    next.lease.assignment_id,request_sha256,serde_json::to_string(&result)?])?;
            tx.execute_batch("PRAGMA defer_foreign_keys=ON;")?;
            tx.execute("UPDATE swarm_runs SET host_config=?2 WHERE id=?1",
                params![run_id,serde_json::to_string(&config)?])?;
            tx.execute("UPDATE swarm_members SET assignment_id=?3 WHERE run_id=?1 AND agent_id=?2 AND assignment_id=?4",
                params![run_id,agent_id,next.lease.assignment_id,source.lease.assignment_id])?;
            let worker = run.agents.iter_mut().find(|a| a.id == agent_id).context("missing worker")?;
            worker.assignment_id = next.lease.assignment_id.clone();
            worker.status = AgentStatus::Queued;
            worker.outcome = None;
            attempt.assignment_id = next.lease.assignment_id.clone();
            attempt.status = AttemptStatus::Queued;
            attempt.finished_at_ms = None;
            attempt.status_reason = None;
            tx.execute("UPDATE swarm_task_attempts SET assignment_id=?2,status='queued',document=?3 WHERE id=?1",
                params![attempt.id,attempt.assignment_id,serde_json::to_string(&attempt)?])?;
            save(&tx,&mut run)?;
            tx.commit()?;
            Ok(result)
        })
    }
}
