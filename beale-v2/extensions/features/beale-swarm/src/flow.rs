use anyhow::{Result, ensure};
use beale_contracts::agent_state::Ending;
use beale_contracts::swarm::{Agent, AgentStatus, Delegate, FlowId, Run};
use std::{collections::BTreeMap, sync::Arc};

/// Policies decide progression; the store validates transitions and the host
/// performs effects. Changing a default never changes a persisted run's policy.
pub trait Flow: Send + Sync {
    fn id(&self) -> FlowId;
    fn admit(&self, run: &Run, parent: &Agent, request: &Delegate) -> Result<()>;
    fn plan(&self, run: &Run) -> Result<Vec<Directive>>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Directive {
    Dispatch(String),
    Stop(String),
    Finish {
        agent_id: String,
        status: AgentStatus,
    },
}

pub struct Lineage;
impl Flow for Lineage {
    fn id(&self) -> FlowId {
        FlowId::lineage()
    }
    fn admit(&self, _run: &Run, parent: &Agent, _request: &Delegate) -> Result<()> {
        ensure!(
            parent.status == AgentStatus::Running
                && parent.outcome.is_none()
                && !parent.cancel_requested,
            "parent cannot delegate in its current state"
        );
        ensure!(
            parent.parent_id.is_none() || parent.allow_subdelegation,
            "this agent cannot delegate further; complete its assigned work directly"
        );
        Ok(())
    }
    fn plan(&self, run: &Run) -> Result<Vec<Directive>> {
        let mut actions = Vec::new();
        // Leaves settle before their parents; a parent's answer is not evidence
        // that its children stopped or that their work succeeded.
        for agent in run.agents.iter().rev().filter(|a| !a.status.terminal()) {
            if matches!(agent.status, AgentStatus::Queued | AgentStatus::Dispatching)
                && !agent.cancel_requested
            {
                actions.push(Directive::Dispatch(agent.id.clone()));
            } else if agent.cancel_requested && agent.outcome.is_none() {
                actions.push(Directive::Stop(agent.id.clone()));
            } else if let Some(outcome) = &agent.outcome
                && run
                    .agents
                    .iter()
                    .filter(|a| a.parent_id.as_deref() == Some(&agent.id))
                    .all(|a| a.status.terminal())
            {
                let failed_child = run.agents.iter().any(|a| {
                    a.parent_id.as_deref() == Some(&agent.id) && a.status == AgentStatus::Failed
                });
                let status = if agent.cancel_requested || outcome.ending == Ending::Stopped {
                    AgentStatus::Cancelled
                } else if outcome.ending == Ending::Answer && !failed_child {
                    AgentStatus::Completed
                } else {
                    AgentStatus::Failed
                };
                actions.push(Directive::Finish {
                    agent_id: agent.id.clone(),
                    status,
                });
            }
        }
        Ok(actions)
    }
}
pub struct Orchestrated;
impl Flow for Orchestrated {
    fn id(&self) -> FlowId {
        FlowId::orchestrated()
    }
    fn admit(&self, run: &Run, parent: &Agent, request: &Delegate) -> Result<()> {
        ensure!(
            !request.allow_subdelegation
                && parent.status == AgentStatus::Running
                && parent.outcome.is_none()
                && !parent.cancel_requested
                && (parent.role == "orchestrator"
                    && parent.parent_id.as_deref() == Some(&run.root_agent_id)
                    || parent.role != "main" && parent.role != "orchestrator"),
            "orchestrated workers require an active parent and orchestrator approval"
        );
        Ok(())
    }
    fn plan(&self, run: &Run) -> Result<Vec<Directive>> {
        ensure!(
            run.agents.iter().any(|agent| {
                agent.role == "orchestrator"
                    && agent.parent_id.as_deref() == Some(&run.root_agent_id)
            }),
            "orchestrated run has no coordinator"
        );
        Lineage.plan(run)
    }
}
#[derive(Clone)]
pub struct Registry(BTreeMap<FlowId, Arc<dyn Flow>>);
impl Default for Registry {
    fn default() -> Self {
        Self(BTreeMap::from([
            (FlowId::lineage(), Arc::new(Lineage) as Arc<dyn Flow>),
            (
                FlowId::orchestrated(),
                Arc::new(Orchestrated) as Arc<dyn Flow>,
            ),
        ]))
    }
}
impl Registry {
    pub fn register(&mut self, flow: Arc<dyn Flow>) -> Result<()> {
        let id = flow.id();
        ensure!(
            beale_contracts::swarm::identifier(&id.name)
                && id.version > 0
                && !self.0.contains_key(&id),
            "invalid or duplicate flow version"
        );
        self.0.insert(id, flow);
        Ok(())
    }
    pub fn get(&self, id: &FlowId) -> Result<&dyn Flow> {
        self.0
            .get(id)
            .map(Arc::as_ref)
            .ok_or_else(|| anyhow::anyhow!("persisted Swarm flow version is unavailable"))
    }
}
