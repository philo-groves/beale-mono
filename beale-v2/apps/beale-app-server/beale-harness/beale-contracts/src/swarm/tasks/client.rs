//! Version 1 JSON contract for read-only workspace task inspection. The task,
//! attempt and assessment documents in this envelope use task schema 1.
use super::*;
pub mod abandon;
pub mod cancel;
pub mod compute;
pub mod operator;
pub mod requeue;
pub mod sidebar;
pub const PATH: &str = "/v1/swarm/tasks/query";
pub const VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 4096;
pub const MAX_RESPONSE_BYTES: usize = 1024 * 1024 + 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    pub workspace_id: String,
    pub query: TaskQuery,
}
impl Request {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != VERSION || !identifier(&self.workspace_id) {
            return Err("invalid task query envelope");
        }
        self.query.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u32,
    pub workspace_id: String,
    pub observation: TaskObservation,
    pub compute: Option<compute::Compute>,
    pub can_cancel: bool,
    pub can_requeue: bool,
    /// The task's dispatched execution is stuck and may be abandoned.
    #[serde(default)]
    pub can_abandon: bool,
    /// Why the task's queued execution has not been placed on compute yet.
    #[serde(default)]
    pub placement_issue: Option<String>,
}
impl Response {
    pub fn validate(&self, request: &Request) -> Result<(), &'static str> {
        request.validate()?;
        if self.version != VERSION || self.workspace_id != request.workspace_id {
            return Err("task response ownership/version mismatch");
        }
        match (&self.observation, &self.compute) {
            (TaskObservation::List { .. }, None) => {}
            (TaskObservation::Detail { task, .. }, Some(compute))
                if !compute.label.is_empty()
                    && compute.label.len() <= 256
                    && (!compute.editable || task.status == TaskStatus::Queued) => {}
            _ => return Err("invalid task compute detail"),
        }
        if self.can_cancel
            && !matches!(&self.observation,TaskObservation::Detail {task,..} if matches!(task.status,TaskStatus::Queued|TaskStatus::Blocked))
        {
            return Err("invalid task cancellation eligibility");
        }
        if self.placement_issue.as_ref().is_some_and(|issue| {
            issue.is_empty()
                || issue.len() > 256
                || !matches!(&self.observation, TaskObservation::Detail { .. })
        }) {
            return Err("invalid task placement detail");
        }
        if self.can_abandon && !matches!(&self.observation, TaskObservation::Detail { .. }) {
            return Err("invalid task abandonment eligibility");
        }
        if self.can_requeue
            && !matches!(&self.observation,TaskObservation::Detail {task,..} if matches!(task.status,TaskStatus::Cancelled|TaskStatus::Failed))
        {
            return Err("invalid task requeue eligibility");
        }
        let check_task = |task: &Task| -> Result<(), &'static str> {
            if task.schema_version != SCHEMA_VERSION
                || task.workspace_id != request.workspace_id
                || !identifier(&task.id)
            {
                return Err("invalid task document");
            }
            task.spec.validate()
        };
        let (ids, next): (Vec<&str>, &Option<String>) = match &self.observation {
            TaskObservation::List {
                tasks,
                next_after_id,
            } if request.query.task_id.is_empty() => {
                for task in tasks {
                    check_task(task)?;
                }
                (
                    tasks.iter().map(|task| task.id.as_str()).collect(),
                    next_after_id,
                )
            }
            TaskObservation::Detail {
                task,
                attempts,
                decision,
                next_after_id,
            } if task.id == request.query.task_id => {
                check_task(task)?;
                for item in attempts {
                    let attempt = &item.attempt;
                    if attempt.schema_version != SCHEMA_VERSION
                        || attempt.task_id != task.id
                        || [
                            &attempt.id,
                            &attempt.run_id,
                            &attempt.agent_id,
                            &attempt.assignment_id,
                        ]
                        .iter()
                        .any(|id| !identifier(id))
                        || item.outcome.as_ref().is_some_and(|outcome| {
                            outcome.answer.len() > super::super::MAX_RESULT_BYTES
                        })
                    {
                        return Err("invalid task attempt");
                    }
                    attempt.spec.validate()?;
                }
                if let Some(record) = decision {
                    record.request.validate()?;
                    if record.request.task_id != task.id {
                        return Err("invalid task assessment");
                    }
                }
                (
                    attempts
                        .iter()
                        .map(|item| item.attempt.id.as_str())
                        .collect(),
                    next_after_id,
                )
            }
            _ => return Err("unexpected task response"),
        };
        if ids.len() > request.query.limit as usize
            || ids
                .first()
                .is_some_and(|id| *id <= request.query.after_id.as_str())
            || ids.windows(2).any(|pair| pair[0] >= pair[1])
            || next
                .as_ref()
                .is_some_and(|next| ids.last().copied() != Some(next.as_str()))
        {
            return Err("invalid task pagination");
        }
        Ok(())
    }
}
