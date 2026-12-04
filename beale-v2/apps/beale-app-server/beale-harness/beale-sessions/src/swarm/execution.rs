use super::{Service, allocation::Candidate};
use anyhow::Result;
use beale_contracts::{
    runner::{Progress, ProgressUpdate},
    swarm::{AgentStatus, Run, execution},
    swarm_compute::{Request, Response},
};
use beale_storage::rusqlite::params;
use futures_util::future::try_join_all;
use std::collections::{BTreeMap, BTreeSet};

impl Service {
    pub(super) async fn execution_snapshot(
        &self,
        request: &execution::Request,
    ) -> Result<execution::Response> {
        let runs: Vec<String> = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT document FROM swarm_runs WHERE workspace_id=?1 AND session_id=?2",
            )?;
            Ok(query
                .query_map(params![request.workspace_id, request.session_id], |row| {
                    row.get(0)
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let mut agents = BTreeMap::new();
        for encoded in runs {
            let run: Run = serde_json::from_str(&encoded)?;
            for agent in run.agents {
                agents.insert(agent.assignment_id.clone(), agent);
            }
        }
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
        for (assignment_id, encoded, runtime_id, released) in placements {
            let Some(agent) = agents.get(&assignment_id) else {
                continue;
            };
            let candidate: Candidate = serde_json::from_str(&encoded)?;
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
                members.push(execution::Agent {
                    id: agent.id.clone(),
                    role: agent.role.clone(),
                    last_message: self.latest_commentary(&assignment_id)?,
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
            if let Some(observed) = self.journal.observation(id, crate::runner::now())?
                && observed.assignment.runner_id == crate::runner::HOST_RUNNER
            {
                has_host = true;
                if !observed.completed && !agent.status.terminal() {
                    host_agents.push(execution::Agent {
                        id: agent.id.clone(),
                        role: agent.role.clone(),
                        last_message: self.latest_commentary(id)?,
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
        Ok(execution::Response {
            version: execution::VERSION,
            workspace_id: request.workspace_id.clone(),
            session_id: request.session_id.clone(),
            servers,
        })
    }

    fn latest_commentary(&self, assignment_id: &str) -> Result<String> {
        let documents: Vec<String> = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT document FROM runner_progress WHERE assignment_id=?1 ORDER BY sequence DESC LIMIT 64",
            )?;
            Ok(query.query_map([assignment_id], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        Ok(documents
            .into_iter()
            .filter_map(|document| {
                let update = serde_json::from_str::<ProgressUpdate>(&document).ok()?;
                match update.event {
                    Progress::Commentary { text } => Some(
                        text.chars()
                            .scan(0, |bytes, character| {
                                *bytes += character.len_utf8();
                                (*bytes <= 2048).then_some(character)
                            })
                            .collect(),
                    ),
                    Progress::ExecutionOutput { .. } => None,
                }
            })
            .next()
            .unwrap_or_default())
    }
}
