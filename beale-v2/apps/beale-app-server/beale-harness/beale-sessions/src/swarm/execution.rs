use super::{Service, allocation::Candidate};
use anyhow::Result;
use beale_contracts::{
    compute::Selection,
    runner::{Progress, ProgressUpdate, Purpose},
    swarm::{Agent, AgentStatus, FlowId, Run, execution},
    swarm_compute::{Request, Response},
};
use beale_storage::rusqlite::{OptionalExtension, params};
use futures_util::future::try_join_all;
use std::collections::{BTreeMap, BTreeSet};

fn selected_cluster(agent: &Agent, flow: &FlowId, selection: &Selection) -> Option<uuid::Uuid> {
    if (agent.parent_id.is_none() && agent.role == "main")
        || (flow == &FlowId::orchestrated() && agent.role == "orchestrator")
    {
        selection.lead
    } else {
        match agent.purpose {
            Purpose::Discovery => selection.discovery,
            Purpose::Validation => selection.validation,
        }
    }
}

impl Service {
    pub(super) async fn execution_snapshot(
        &self,
        request: &execution::Request,
    ) -> Result<execution::Response> {
        let runs: Vec<String> = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT document FROM swarm_runs WHERE workspace_id=?1 AND session_id=?2 ORDER BY rowid",
            )?;
            Ok(query
                .query_map(params![request.workspace_id, request.session_id], |row| {
                    row.get(0)
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let selection = self.db.session_compute(&request.session_id)?;
        let runs = runs
            .iter()
            .map(|encoded| serde_json::from_str(encoded))
            .collect::<std::result::Result<Vec<Run>, _>>()?;
        let identity = beale_swarm::store::SessionIdentity::from_runs(&runs);
        let inventory = self.db.compute_inventory()?.inventory;
        let mut agents = BTreeMap::new();
        let mut clusters = BTreeMap::new();
        let mut lineage = BTreeMap::new();
        for run in runs {
            for agent in run.agents {
                lineage.insert(
                    identity.canonical(&agent.id).to_owned(),
                    execution::LineageAgent {
                        id: identity.canonical(&agent.id).to_owned(),
                        parent_agent_id: agent
                            .parent_id
                            .as_deref()
                            .map(|parent| identity.canonical(parent).to_owned()),
                        role: agent.role.clone(),
                        status: match agent.status {
                            AgentStatus::Queued => "queued",
                            AgentStatus::Dispatching => "dispatching",
                            AgentStatus::Running => "running",
                            AgentStatus::Joining => "joining",
                            AgentStatus::Uncertain => "uncertain",
                            AgentStatus::Completed => "completed",
                            AgentStatus::Failed => "failed",
                            AgentStatus::Cancelled => "cancelled",
                        }
                        .into(),
                    },
                );
                if identity.is_main(&agent.id) && identity.latest_main() != Some(agent.id.as_str())
                {
                    continue;
                }
                let cluster_id = selected_cluster(&agent, &run.flow, &selection);
                let cluster_name = cluster_id.and_then(|id| {
                    inventory
                        .clusters
                        .iter()
                        .find(|cluster| cluster.id == id)
                        .map(|cluster| cluster.name.clone())
                });
                clusters.insert(agent.assignment_id.clone(), (cluster_id, cluster_name));
                agents.insert(agent.assignment_id.clone(), agent);
            }
        }
        // One database lock covers the per-agent reads. Acquiring it once for
        // every agent makes this snapshot exceed the UI deadline under load.
        let (host_assignments, progress) = self.agent_activity(&agents)?;
        let placements: Vec<(String, String, String, bool)> = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT p.assignment_id,p.candidate,p.runtime_id,p.released
                 FROM swarm_compute_placements p
                 JOIN swarm_members m ON m.assignment_id=p.assignment_id
                 JOIN swarm_runs r ON r.id=m.run_id
                 WHERE r.workspace_id=?1 AND r.session_id=?2 AND p.runtime_id IS NOT NULL",
            )?;
            Ok(query
                .query_map(params![request.workspace_id, request.session_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let mut placed: BTreeMap<String, BTreeMap<String, Vec<execution::Agent>>> = BTreeMap::new();
        let mut agent_servers = BTreeMap::new();
        for (assignment_id, encoded, runtime_id, released) in placements {
            let Some(agent) = agents.get(&assignment_id) else {
                continue;
            };
            let candidate: Candidate = serde_json::from_str(&encoded)?;
            agent_servers.insert(assignment_id.clone(), candidate.host.clone());
            if agent.status.terminal() {
                continue;
            }
            let members = placed
                .entry(candidate.host)
                .or_default()
                .entry(runtime_id)
                .or_default();
            if !released
                && matches!(
                    agent.status,
                    AgentStatus::Running | AgentStatus::Joining | AgentStatus::Uncertain
                )
            {
                let (cluster_id, cluster_name) =
                    clusters.get(&assignment_id).cloned().unwrap_or_default();
                members.push(execution::Agent {
                    id: identity.canonical(&agent.id).to_owned(),
                    role: agent.role.clone(),
                    last_message: progress.get(&assignment_id).cloned().unwrap_or_default(),
                    cluster_id,
                    cluster_name,
                });
            }
        }
        let servers = try_join_all(placed.into_iter().map(|(host, resources)| async move {
            let Response::Topology { instances } =
                self.allocator.hosts.call(&host, Request::Topology).await?
            else {
                anyhow::bail!("compute topology unavailable");
            };
            let ids: BTreeSet<_> = resources.keys().collect();
            let resources: Vec<_> = instances
                .into_iter()
                .filter(|item| ids.contains(&item.id))
                .map(|item| execution::Resource {
                    id: item.id.clone(),
                    key: item.resource_key,
                    max_concurrent_agents: item.max_concurrent_agents.max(1),
                    prepared: item.prepared,
                    agents: resources.get(&item.id).cloned().unwrap_or_default(),
                })
                .collect();
            Ok::<_, anyhow::Error>(execution::Server {
                id: host,
                resources,
            })
        }))
        .await?;
        let mut servers: Vec<_> = servers
            .into_iter()
            .filter(|server| !server.resources.is_empty())
            .collect();
        let mut host_agents = Vec::new();
        let mut has_host = false;
        for (id, agent) in &agents {
            if let Some(completed) = host_assignments.get(id) {
                has_host = true;
                agent_servers.insert(id.clone(), beale_contracts::compute::LOCAL_HOST.into());
                if !*completed && !agent.status.terminal() {
                    let (cluster_id, cluster_name) = clusters.get(id).cloned().unwrap_or_default();
                    host_agents.push(execution::Agent {
                        id: identity.canonical(&agent.id).to_owned(),
                        role: agent.role.clone(),
                        last_message: progress.get(id).cloned().unwrap_or_default(),
                        cluster_id,
                        cluster_name,
                    });
                }
            }
        }
        if has_host {
            let resource = execution::Resource {
                id: crate::runner::HOST_RUNNER.into(),
                key: "Host machine".into(),
                max_concurrent_agents: 1024,
                prepared: true,
                agents: host_agents,
            };
            if let Some(server) = servers
                .iter_mut()
                .find(|server| server.id == beale_contracts::compute::LOCAL_HOST)
            {
                server.resources.insert(0, resource);
            } else {
                servers.push(execution::Server {
                    id: beale_contracts::compute::LOCAL_HOST.into(),
                    resources: vec![resource],
                });
            }
        }
        let completed = agents
            .iter()
            .filter(|(_, agent)| agent.status == AgentStatus::Completed && agent.role != "main")
            .map(|(assignment_id, agent)| {
                let (cluster_id, cluster_name) =
                    clusters.get(assignment_id).cloned().unwrap_or_default();
                execution::CompletedAgent {
                    agent: execution::Agent {
                        id: agent.id.clone(),
                        role: agent.role.clone(),
                        last_message: String::new(),
                        cluster_id,
                        cluster_name,
                    },
                    server_id: agent_servers
                        .get(assignment_id)
                        .cloned()
                        .unwrap_or_else(|| beale_contracts::compute::LOCAL_HOST.into()),
                }
            })
            .collect();
        let (conversations, conversations_truncated) = self
            .store
            .session_conversations(&request.workspace_id, &request.session_id)?;
        Ok(execution::Response {
            lineage: lineage.into_values().collect(),
            conversations,
            conversations_truncated,
            version: execution::VERSION,
            workspace_id: request.workspace_id.clone(),
            session_id: request.session_id.clone(),
            servers,
            completed,
        })
    }

    fn agent_activity(
        &self,
        agents: &BTreeMap<String, Agent>,
    ) -> Result<(BTreeMap<String, bool>, BTreeMap<String, String>)> {
        self.db.with_connection(|db| {
            let mut assignments = db.prepare(
                "SELECT runner_id,completed FROM runner_assignments WHERE id=?1",
            )?;
            let mut updates = db.prepare(
                "SELECT document FROM runner_progress WHERE assignment_id=?1 ORDER BY sequence DESC LIMIT 64",
            )?;
            let mut host = BTreeMap::new();
            let mut progress = BTreeMap::new();
            for (id, agent) in agents {
                let assignment: Option<(String, bool)> = assignments
                    .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?;
                if let Some((runner, completed)) = assignment
                    && runner == crate::runner::HOST_RUNNER
                {
                    host.insert(id.clone(), completed);
                }
                if matches!(agent.status, AgentStatus::Running | AgentStatus::Joining | AgentStatus::Uncertain) {
                    let mut rows = updates.query([id])?;
                    while let Some(row) = rows.next()? {
                        let document: String = row.get(0)?;
                        let Ok(update) = serde_json::from_str::<ProgressUpdate>(&document) else {
                            continue;
                        };
                        if let Progress::Commentary { text } = update.event {
                            progress.insert(id.clone(), truncate_commentary(&text));
                            break;
                        }
                    }
                }
            }
            Ok((host, progress))
        })
    }
}

fn truncate_commentary(text: &str) -> String {
    text.chars()
        .scan(0, |bytes, character| {
            *bytes += character.len_utf8();
            (*bytes <= 2048).then_some(character)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_identity_preserves_named_children_instead_of_merging_roles() {
        let root = Agent {
            id: "main-first-example".into(),
            assignment_id: "assignment-first-example".into(),
            parent_id: None,
            role: "main".into(),
            task: "Example task".into(),
            purpose: Purpose::Discovery,
            allow_subdelegation: true,
            status: AgentStatus::Completed,
            cancel_requested: false,
            outcome: None,
        };
        let mut first = Run {
            schema_version: beale_contracts::swarm::SCHEMA_VERSION,
            id: "run-first-example".into(),
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            flow: FlowId::lineage(),
            revision: 0,
            root_agent_id: root.id.clone(),
            agents: vec![root.clone()],
        };
        let mut child = root.clone();
        child.id = "child-named-main-example".into();
        child.parent_id = Some(root.id.clone());
        first.agents.push(child);
        let mut next = first.clone();
        next.id = "run-next-example".into();
        next.root_agent_id = "main-next-example".into();
        next.agents[0].id = next.root_agent_id.clone();
        let identity = beale_swarm::store::SessionIdentity::from_runs(&[first, next]);
        assert_eq!(
            identity.canonical("main-next-example"),
            "main-first-example"
        );
        assert_eq!(
            identity.canonical("child-named-main-example"),
            "child-named-main-example"
        );
        assert_eq!(identity.latest_main(), Some("main-next-example"));
    }
    #[test]
    fn snapshot_cluster_matches_scheduler_roles_and_purposes() {
        let lead = uuid::Uuid::from_u128(1);
        let discovery = uuid::Uuid::from_u128(2);
        let validation = uuid::Uuid::from_u128(3);
        let selection = Selection {
            lead: Some(lead),
            discovery: Some(discovery),
            validation: Some(validation),
            ..Selection::default()
        };
        let mut agent = Agent {
            id: "agent-example".into(),
            assignment_id: "assignment-example".into(),
            parent_id: None,
            role: "main".into(),
            task: "Example task".into(),
            purpose: Purpose::Discovery,
            allow_subdelegation: false,
            status: AgentStatus::Running,
            cancel_requested: false,
            outcome: None,
        };
        assert_eq!(
            selected_cluster(&agent, &FlowId::lineage(), &selection),
            Some(lead)
        );
        agent.parent_id = Some("agent-root-example".into());
        agent.role = "worker".into();
        assert_eq!(
            selected_cluster(&agent, &FlowId::lineage(), &selection),
            Some(discovery)
        );
        agent.purpose = Purpose::Validation;
        assert_eq!(
            selected_cluster(&agent, &FlowId::lineage(), &selection),
            Some(validation)
        );
        agent.role = "orchestrator".into();
        assert_eq!(
            selected_cluster(&agent, &FlowId::orchestrated(), &selection),
            Some(lead)
        );
        assert_eq!(
            selected_cluster(&agent, &FlowId::orchestrated(), &Selection::default()),
            None
        );
    }
}
