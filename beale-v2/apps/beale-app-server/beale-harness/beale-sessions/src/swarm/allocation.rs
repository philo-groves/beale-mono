//! Placement policy and durable origin-side intent. Remote reservation replies
//! may be lost: persist the chosen host before contacting it and replay there.
use anyhow::{Context, Result, ensure};
use beale_contracts::{
    compute::{Inventory, LOCAL_HOST, MemberId, Selection},
    runner::{Assignment, Purpose},
    swarm_compute::*,
};
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub trait Hosts: Send + Sync {
    fn call<'a>(&'a self, host: &'a str, request: Request) -> BoxFuture<'a, Result<Response>>;
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub host: String,
    pub resource: Resource,
}

fn selected_cluster(selection: &Selection, purpose: Purpose) -> (Option<uuid::Uuid>, bool) {
    if let Some(id) = selection.agent {
        (Some(id), false)
    } else {
        (
            match purpose {
                Purpose::Discovery => selection.discovery,
                Purpose::Validation => selection.validation,
            },
            true,
        )
    }
}

/// Local Only selects the current host, never its virtualization inventory.
/// Inference server members route model calls; VM/container members name guest execution.
pub fn runs_on_host(
    inventory: &Inventory,
    selection: &Selection,
    workspace: &str,
    purpose: Purpose,
) -> Result<bool> {
    let (cluster, _) = selected_cluster(selection, purpose);
    let Some(id) = cluster else {
        return Ok(true);
    };
    let cluster = inventory
        .clusters
        .iter()
        .find(|cluster| cluster.id == id)
        .context("selected compute cluster no longer exists")?;
    ensure!(
        cluster.available_for(workspace),
        "cluster is unavailable for workspace"
    );
    Ok(false)
}

pub fn eligible_hosts(
    inventory: &Inventory,
    selection: &Selection,
    workspace: &str,
    purpose: Purpose,
) -> Result<Vec<String>> {
    let (cluster, _) = selected_cluster(selection, purpose);
    let Some(id) = cluster else {
        return Ok(vec![LOCAL_HOST.into()]);
    };
    let cluster = inventory
        .clusters
        .iter()
        .find(|c| c.id == id)
        .context("selected compute cluster no longer exists")?;
    ensure!(
        cluster.workspace_scope.all_workspaces
            || cluster
                .workspace_scope
                .workspace_ids
                .iter()
                .any(|id| id == workspace),
        "cluster is unavailable for workspace"
    );
    let mut hosts = Vec::new();
    for member in &cluster.members {
        match &member.id {
            MemberId::Server { .. } => {}
            MemberId::Vm { host, .. } => hosts.push(host.clone()),
            MemberId::Container { id } => inventory
                .containers
                .iter()
                .find(|c| c.id == *id)
                .into_iter()
                .flat_map(|c| c.host_ids())
                .for_each(|host| hosts.push(host.to_owned())),
        }
    }
    hosts.sort();
    hosts.dedup();
    Ok(hosts)
}

/// Only explicitly selected VM/container members are guest candidates.
/// Inference server membership and Local Only never expand into virtualization resources.
pub fn candidates(
    inventory: &Inventory,
    selection: &Selection,
    workspace: &str,
    purpose: Purpose,
    mut snapshots: Vec<(String, Snapshot)>,
) -> Result<Vec<Candidate>> {
    if runs_on_host(inventory, selection, workspace, purpose)? {
        return Ok(Vec::new());
    }
    let hosts = eligible_hosts(inventory, selection, workspace, purpose)?;
    snapshots.retain(|(host, _)| hosts.contains(host));
    snapshots.sort_by(|(a, x), (b, y)| {
        y.memory_available
            .cmp(&x.memory_available)
            .then(y.disk_available.cmp(&x.disk_available))
            .then(a.cmp(b))
    });
    let (selected, check_purpose) = selected_cluster(selection, purpose);
    let cluster = selected.and_then(|id| inventory.clusters.iter().find(|c| c.id == id));
    let mut result = Vec::new();
    for (host, snapshot) in snapshots {
        let mut machines = snapshot.machines;
        machines.sort_by_key(|a| {
            (
                !snapshot.warm_resources.contains(&format!("vm:{}", a.id)),
                a.id.clone(),
            )
        });
        for vm in machines {
            if vm.max_concurrent_agents == 0
                || !(vm.all_workspaces || vm.workspace_ids.iter().any(|id| id == workspace))
                || (check_purpose
                    && !match purpose {
                        Purpose::Discovery => vm.discovery,
                        Purpose::Validation => vm.validation,
                    })
            {
                continue;
            }
            if cluster.is_some_and(|c| {
                c.members.iter().any(
                    |m| matches!(&m.id, MemberId::Vm { host: h, id } if h == &host && id == &vm.id),
                )
            }) {
                result.push(Candidate {
                    host: host.clone(),
                    resource: Resource::Vm { id: vm.id },
                });
            }
        }
        let mut containers = inventory
            .containers
            .iter()
            .filter(|c| c.host_ids().contains(&host.as_str()))
            .collect::<Vec<_>>();
        containers.sort_by_key(|c| {
            (
                !snapshot
                    .warm_resources
                    .contains(&format!("container:{}", c.id)),
                c.id,
            )
        });
        for container in containers {
            if cluster.is_some_and(|c| {
                c.members
                    .iter()
                    .any(|m| matches!(&m.id, MemberId::Container { id } if *id == container.id))
            }) {
                result.push(Candidate {
                    host: host.clone(),
                    resource: Resource::Container {
                        definition: container.clone(),
                    },
                });
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod cluster_container_tests {
    use super::*;
    use beale_contracts::compute::{Cluster, Container, ContainerEngine, Member, WorkspaceScope};

    #[test]
    fn cluster_places_distinct_containers_on_three_app_servers() {
        let hosts = [LOCAL_HOST, "server-linux", "server-macos"];
        let containers = hosts
            .iter()
            .enumerate()
            .map(|(index, host)| Container {
                id: uuid::Uuid::from_u128(index as u128 + 1),
                name: format!("Example container {index}"),
                engine: ContainerEngine::Docker,
                host: (*host).into(),
                hosts: Vec::new(),
                image: "example.test/research:1".into(),
                dockerfile: None,
                allow_auto_scaling: false,
                max_concurrent_agents: 1,
            })
            .collect::<Vec<_>>();
        let cluster = Cluster {
            id: uuid::Uuid::from_u128(10),
            name: "Example cross-host cluster".into(),
            members: containers
                .iter()
                .map(|container| Member {
                    id: MemberId::Container { id: container.id },
                    label: container.name.clone(),
                })
                .collect(),
            workspace_scope: WorkspaceScope::default(),
        };
        let inventory = Inventory {
            clusters: vec![cluster.clone()],
            containers,
        };
        let selection = Selection {
            discovery: Some(cluster.id),
            ..Selection::default()
        };
        assert_eq!(
            eligible_hosts(
                &inventory,
                &selection,
                "workspace-example",
                Purpose::Discovery
            )
            .unwrap(),
            hosts
        );
        let snapshots = hosts
            .iter()
            .map(|host| {
                (
                    (*host).to_owned(),
                    Snapshot {
                        memory_available: 1_000_000,
                        disk_available: 1_000_000,
                        machines: Vec::new(),
                        warm_resources: Vec::new(),
                    },
                )
            })
            .collect();
        let result = candidates(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Discovery,
            snapshots,
        )
        .unwrap();
        assert_eq!(result.len(), 3);
        for candidate in result {
            let Resource::Container { definition } = candidate.resource else {
                panic!("expected container candidate")
            };
            assert_eq!(candidate.host, definition.host);
        }
    }
}

pub const MIGRATION: &str = "
CREATE TABLE swarm_compute_placements(assignment_id TEXT PRIMARY KEY, candidate TEXT NOT NULL, runtime_id TEXT, runner_id TEXT, released INTEGER NOT NULL DEFAULT 0);
CREATE TABLE swarm_compute_runners(host TEXT NOT NULL,runtime_id TEXT NOT NULL,runner_id TEXT NOT NULL,PRIMARY KEY(host,runtime_id));
CREATE TABLE swarm_compute_bootstraps(runner_id TEXT PRIMARY KEY,document TEXT NOT NULL);
CREATE TABLE swarm_compute_instances(id TEXT PRIMARY KEY,owner TEXT NOT NULL,resource_key TEXT NOT NULL,resource TEXT NOT NULL,prepared INTEGER NOT NULL DEFAULT 0,attempted INTEGER NOT NULL DEFAULT 0);
CREATE TABLE swarm_compute_slots(owner TEXT NOT NULL,assignment_id TEXT NOT NULL,runtime_id TEXT NOT NULL,request TEXT NOT NULL,released INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(owner,assignment_id));
";

const PLACEMENT_BACKOFF_MS: u64 = 30_000;

/// The recorded kind of placement failure for an assignment, if any.
pub(super) fn placement_issue(
    db: &beale_storage::rusqlite::Connection,
    id: &str,
) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT kind FROM swarm_dispatch_retries WHERE assignment_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?)
}

/// How often the origin renews the owner's reservation for dispatched work.
const RENEW_INTERVAL_MS: u64 = 60_000;

#[derive(Clone)]
pub struct Allocator {
    pub db: HostDatabase,
    pub journal: crate::runner::Journal,
    pub hosts: Arc<dyn Hosts>,
    enrollment: Arc<tokio::sync::Mutex<()>>,
    recovery_backoff: Arc<std::sync::Mutex<std::collections::HashMap<String, u64>>>,
}
impl Allocator {
    pub fn new(
        db: HostDatabase,
        journal: crate::runner::Journal,
        hosts: Arc<dyn Hosts>,
    ) -> Result<Self> {
        super::memory::migrate(&db)?;
        Ok(Self {
            db,
            journal,
            hosts,
            enrollment: Arc::new(tokio::sync::Mutex::new(())),
            recovery_backoff: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        })
    }
    pub fn selection(&self, assignment: &Assignment) -> Result<Selection> {
        self.db.session_compute(&assignment.session_id)
    }
    /// A stopped guest resource or runner is definitive process-loss evidence. Reissue its
    /// process-bound enrollment before restarting it; the journal fences every
    /// unfinished assignment on that runner in the same transaction.
    /// `None` means the manager could not be probed yet. It must not be
    /// interpreted as evidence that a saved runner is still alive.
    pub async fn recover_stopped(&self, id: &str) -> Result<Option<bool>> {
        let placement: Option<(String, String, String)> = self.db.with_connection(|db| {
            Ok(db.query_row(
                "SELECT candidate,runtime_id,runner_id FROM swarm_compute_placements WHERE assignment_id=?1 AND released=0 AND runtime_id IS NOT NULL AND runner_id IS NOT NULL",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?)
        })?;
        let Some((candidate, runtime_id, runner)) = placement else {
            return Ok(None);
        };
        let candidate: Candidate = serde_json::from_str(&candidate)?;
        // Serialize the liveness check with enrollment and recheck backoff
        // after waiting. Otherwise every concurrent placement can enter the
        // slow manager probe before the first failure starts its backoff.
        let _enrollment = self.enrollment.lock().await;
        let key = format!("{}:{runtime_id}", candidate.host);
        let now = crate::runner::now();
        {
            let mut backoff = self
                .recovery_backoff
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            backoff.retain(|_, deadline| *deadline > now);
            if backoff.contains_key(&key) {
                return Ok(None);
            }
        }
        let result = self
            .recover_stopped_placed(&candidate, &runtime_id, &runner)
            .await;
        if result.is_err() {
            self.recovery_backoff
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(key, crate::runner::now().saturating_add(30_000));
        }
        result.map(Some)
    }
    async fn recover_stopped_placed(
        &self,
        candidate: &Candidate,
        runtime_id: &str,
        runner: &str,
    ) -> Result<bool> {
        let Response::Stopped { stopped } = self
            .hosts
            .call(
                &candidate.host,
                Request::Stopped {
                    runtime_id: runtime_id.to_owned(),
                },
            )
            .await
            .context(super::SetupError::Manager)?
        else {
            anyhow::bail!("guest termination observation unavailable");
        };
        let pending = self.journal.pending_instance(runner)?;
        let endpoint = self.hosts.endpoint(&candidate.host, &candidate.resource)?;
        if stopped {
            let bootstrap = if let Some(instance) = pending.as_deref() {
                self.journal.renew_enrollment(
                    runner,
                    runtime_id,
                    instance,
                    &endpoint,
                    crate::runner::now(),
                )?
            } else if let Some(previous) = self.journal.descriptor(runner)? {
                let next = uuid::Uuid::new_v4().to_string();
                self.journal.replace_process(
                    crate::runner::ProcessReplacement {
                        runner_id: runner,
                        resource_id: runtime_id,
                        previous_instance: &previous.instance_id,
                        replacement_instance: &next,
                        endpoint: &endpoint,
                    },
                    crate::runner::now(),
                )?
            } else {
                self.journal.renew_initial_enrollment(
                    runner,
                    runtime_id,
                    &endpoint,
                    crate::runner::now(),
                )?
            };
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_bootstraps SET document=?2 WHERE runner_id=?1",
                    params![runner, serde_json::to_string(&bootstrap)?],
                )?;
                Ok(())
            })?;
            ensure!(
                matches!(
                    self.hosts
                        .call(
                            &candidate.host,
                            Request::RecoverStopped {
                                runtime_id: runtime_id.to_owned()
                            },
                        )
                        .await?,
                    Response::Recovered
                ),
                "stopped guest recovery was not acknowledged"
            );
        }
        if stopped || pending.is_some() {
            let Response::Prepared { attempted } = self
                .hosts
                .call(
                    &candidate.host,
                    Request::Prepare {
                        runtime_id: runtime_id.to_owned(),
                    },
                )
                .await?
            else {
                anyhow::bail!("guest preparation incomplete");
            };
            if !attempted {
                let mut bootstrap: beale_contracts::runner::Bootstrap =
                    self.db.with_connection(|db| {
                        let value: String = db.query_row(
                            "SELECT document FROM swarm_compute_bootstraps WHERE runner_id=?1",
                            [&runner],
                            |row| row.get(0),
                        )?;
                        Ok(serde_json::from_str(&value)?)
                    })?;
                if !stopped || bootstrap.expires_at_ms <= crate::runner::now() + 10_000 {
                    let replacement = pending
                        .clone()
                        .or_else(|| bootstrap.replacement_instance.clone());
                    bootstrap = if let Some(instance) = replacement {
                        self.journal.renew_enrollment(
                            &runner,
                            &runtime_id,
                            &instance,
                            &endpoint,
                            crate::runner::now(),
                        )?
                    } else {
                        self.journal.renew_initial_enrollment(
                            &runner,
                            &runtime_id,
                            &endpoint,
                            crate::runner::now(),
                        )?
                    };
                    self.db.with_connection(|db| {
                        db.execute(
                            "UPDATE swarm_compute_bootstraps SET document=?2 WHERE runner_id=?1",
                            params![runner, serde_json::to_string(&bootstrap)?],
                        )?;
                        Ok(())
                    })?;
                }
                ensure!(
                    matches!(
                        self.hosts
                            .call(
                                &candidate.host,
                                Request::Launch {
                                    runtime_id: runtime_id.to_owned(),
                                    bootstrap
                                },
                            )
                            .await?,
                        Response::Launched
                    ),
                    "guest relaunch incomplete"
                );
                return Ok(true);
            }
        }
        Ok(stopped)
    }
    pub async fn allocate(&self, assignment: &Assignment) -> Result<Option<String>> {
        self.allocate_with_selection(assignment, &self.selection(assignment)?)
            .await
    }
    pub async fn allocate_with_selection(
        &self,
        assignment: &Assignment,
        selection: &Selection,
    ) -> Result<Option<String>> {
        let id = &assignment.lease.assignment_id;
        ensure!(
            !self.db.with_connection(|db| Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM swarm_compute_cancellations WHERE assignment_id=?1)",
                [id],
                |r| r.get::<_, bool>(0)
            )?))?,
            "task allocation was cancelled"
        );
        self.reconcile_replacement(id).await?;
        // Record that this placement is still wanted, whatever this pass
        // achieves. Placements nobody asks for any more are released by reap.
        self.touch(id)?;
        let saved: Option<(String, Option<String>, bool)> = self.db.with_connection(|db| Ok(db.query_row("SELECT candidate,runtime_id,released FROM swarm_compute_placements WHERE assignment_id=?1", [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?))?;
        if runs_on_host(
            &self.db.compute_inventory()?.inventory,
            selection,
            &assignment.workspace_id,
            assignment.purpose,
        )? {
            ensure!(
                saved.is_none(),
                "existing guest placement must be reconciled before host execution"
            );
            return Ok(Some(crate::runner::HOST_RUNNER.into()));
        }
        let mut choices = if let Some((candidate, _, released)) = &saved {
            ensure!(!released, "placement was released");
            let candidate: Candidate = serde_json::from_str(candidate)?;
            let Response::Snapshot(snapshot) =
                self.hosts.call(&candidate.host, Request::Snapshot).await?
            else {
                anyhow::bail!("compute snapshot unavailable");
            };
            let inventory = self.db.compute_inventory()?.inventory;
            ensure!(
                candidates(
                    &inventory,
                    selection,
                    &assignment.workspace_id,
                    assignment.purpose,
                    vec![(candidate.host.clone(), snapshot)]
                )?
                .contains(&candidate),
                "reserved resource is no longer eligible; cancel or reconcile its placement"
            );
            vec![candidate]
        } else {
            let inventory = self.db.compute_inventory()?.inventory;
            let mut snapshots = Vec::new();
            for host in eligible_hosts(
                &inventory,
                selection,
                &assignment.workspace_id,
                assignment.purpose,
            )? {
                // An unavailable host cannot be ranked from stale capacity.
                if let Ok(Response::Snapshot(snapshot)) =
                    self.hosts.call(&host, Request::Snapshot).await
                {
                    snapshots.push((host, snapshot));
                }
            }
            candidates(
                &inventory,
                selection,
                &assignment.workspace_id,
                assignment.purpose,
                snapshots,
            )?
        };
        let mut endpoint_failure = None;
        for candidate in choices.drain(..) {
            // Validate the host-wide return route before provisioning anything.
            // An unconfigured route must not starve other eligible resources.
            // Once placement is persisted, keep replaying that owner: a lost
            // reservation reply may already have committed a remote effect.
            let endpoint = match self.hosts.endpoint(&candidate.host, &candidate.resource) {
                Ok(endpoint) => endpoint,
                Err(error) if saved.is_none() => {
                    endpoint_failure = Some(error);
                    continue;
                }
                Err(error) => return Err(error),
            };
            let candidate:Candidate=self.db.with_connection(|db| { db.execute("INSERT OR IGNORE INTO swarm_compute_placements(assignment_id,candidate,renewed_at) VALUES(?1,?2,?3)", params![id,serde_json::to_string(&candidate)?,i64::try_from(crate::runner::now())?])?;
                let saved:String=db.query_row("SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1 AND released=0",[id],|r|r.get(0))?;Ok(serde_json::from_str(&saved)?) })?;
            let response = self
                .hosts
                .call(
                    &candidate.host,
                    Request::Reserve {
                        reservation: Reservation {
                            assignment_id: self.reservation_id(id)?,
                            workspace_id: assignment.workspace_id.clone(),
                            purpose: assignment.purpose,
                            resource: candidate.resource.clone(),
                        },
                    },
                )
                .await?;
            let runtime_id = match response {
                Response::Full | Response::MemoryPressure => {
                    self.db.with_connection(|db| { db.execute("DELETE FROM swarm_compute_placements WHERE assignment_id=?1 AND runtime_id IS NULL",[id])?; Ok(()) })?;
                    continue;
                }
                Response::Reserved { runtime_id } => runtime_id,
                _ => anyhow::bail!("unexpected reservation response"),
            };
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET runtime_id=?2,renewed_at=?3 WHERE assignment_id=?1",
                    params![id, runtime_id, i64::try_from(crate::runner::now())?],
                )?;
                Ok(())
            })?;
            let Response::Prepared { attempted } = self
                .hosts
                .call(
                    &candidate.host,
                    Request::Prepare {
                        runtime_id: runtime_id.clone(),
                    },
                )
                .await?
            else {
                anyhow::bail!("guest preparation incomplete");
            };
            let runner = {
                // Several assignments may reserve the same warm runtime at
                // once. Only one may create its runner identity and bootstrap.
                let _enrollment = self.enrollment.lock().await;
                let existing: Option<String> = self.db.with_connection(|db| Ok(db.query_row("SELECT runner_id FROM swarm_compute_runners WHERE host=?1 AND runtime_id=?2",params![candidate.host,runtime_id],|r|r.get(0)).optional()?))?;
                if let Some(runner) = existing {
                    runner
                } else {
                    let (runner, bootstrap) =
                        self.journal
                            .enroll(&runtime_id, &endpoint, crate::runner::now())?;
                    // Save bootstrap and runner atomically before any launch effect.
                    self.db.with_connection(|db| {
                        let tx = db.transaction()?;
                        tx.execute(
                            "INSERT INTO swarm_compute_runners VALUES(?1,?2,?3)",
                            params![candidate.host, runtime_id, runner],
                        )?;
                        tx.execute(
                            "INSERT INTO swarm_compute_bootstraps VALUES(?1,?2)",
                            params![runner, serde_json::to_string(&bootstrap)?],
                        )?;
                        tx.commit()?;
                        Ok(())
                    })?;
                    runner
                }
            };
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET runner_id=?2 WHERE assignment_id=?1",
                    params![id, runner],
                )?;
                Ok(())
            })?;
            if attempted || self.journal.pending_instance(&runner)?.is_some() {
                match self.recover_stopped(id).await? {
                    Some(false) => {}
                    Some(true) | None => return Ok(None),
                }
            }
            if !attempted && !self.journal.ready(&runner)? {
                let mut bootstrap: beale_contracts::runner::Bootstrap =
                    self.db.with_connection(|db| {
                        let value: String = db.query_row(
                            "SELECT document FROM swarm_compute_bootstraps WHERE runner_id=?1",
                            [&runner],
                            |r| r.get(0),
                        )?;
                        Ok(serde_json::from_str(&value)?)
                    })?;
                if bootstrap.expires_at_ms <= crate::runner::now() + 10_000 {
                    bootstrap = self.journal.renew_initial_enrollment(
                        &runner,
                        &runtime_id,
                        &bootstrap.endpoint,
                        crate::runner::now(),
                    )?;
                    self.db.with_connection(|db| {
                        db.execute(
                            "UPDATE swarm_compute_bootstraps SET document=?2 WHERE runner_id=?1",
                            params![runner, serde_json::to_string(&bootstrap)?],
                        )?;
                        Ok(())
                    })?;
                }
                ensure!(
                    matches!(
                        self.hosts
                            .call(
                                &candidate.host,
                                Request::Launch {
                                    runtime_id,
                                    bootstrap
                                }
                            )
                            .await?,
                        Response::Launched
                    ),
                    "guest launch incomplete"
                );
            }
            return Ok(self.journal.ready(&runner)?.then_some(runner));
        }
        if let Some(error) = endpoint_failure {
            return Err(error);
        }
        Ok(None)
    }
    pub fn reserved(&self, id: &str) -> Result<bool> {
        self.db.with_connection(|db|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM swarm_compute_placements WHERE assignment_id=?1 AND runtime_id IS NOT NULL AND released=0)",[id],|r|r.get(0))?))
    }
    pub async fn dispatched(&self, id: &str) -> Result<()> {
        if !self.journal.has_activity(id)? {
            return Ok(());
        }
        let candidate:Option<String>=self.db.with_connection(|db|Ok(db.query_row("SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1 AND dispatch_ack=0 AND released=0",[id],|r|r.get(0)).optional()?))?;
        if let Some(candidate) = candidate {
            let candidate: Candidate = serde_json::from_str(&candidate)?;
            ensure!(
                matches!(
                    self.hosts
                        .call(
                            &candidate.host,
                            Request::Dispatched {
                                assignment_id: self.reservation_id(id)?
                            }
                        )
                        .await?,
                    Response::Recorded
                ),
                "dispatch accounting unavailable"
            );
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET dispatch_ack=1 WHERE assignment_id=?1",
                    [id],
                )?;
                Ok(())
            })?;
        }
        Ok(())
    }
    pub async fn release(&self, id: &str) -> Result<()> {
        let candidate:Option<String>=self.db.with_connection(|db| Ok(db.query_row("SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1 AND released=0",[id],|r|r.get(0)).optional()?))?;
        if let Some(candidate) = candidate {
            let candidate: Candidate = serde_json::from_str(&candidate)?;
            ensure!(
                matches!(
                    self.hosts
                        .call(
                            &candidate.host,
                            Request::Release {
                                assignment_id: self.reservation_id(id)?
                            }
                        )
                        .await?,
                    Response::Released
                ),
                "capacity release incomplete"
            );
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET released=1 WHERE assignment_id=?1",
                    [id],
                )?;
                Ok(())
            })?;
        }
        Ok(())
    }
    pub(super) fn reservation_id(&self, id: &str) -> Result<String> {
        self.db.with_connection(|db| Ok(db.query_row("SELECT reservation_id FROM swarm_compute_reservation_ids WHERE assignment_id=?1",[id],|r|r.get(0)).optional()?.unwrap_or_else(||id.to_owned())))
    }
    async fn reconcile_replacement(&self, id: &str) -> Result<()> {
        let next: Option<String> = self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT reservation_id FROM swarm_compute_replacements WHERE assignment_id=?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?)
        })?;
        if let Some(next) = next {
            ensure!(
                self.journal
                    .observation(id, crate::runner::now())?
                    .is_none(),
                "cannot replace dispatched work"
            );
            self.release(id).await?;
            self.db.with_connection(|db| {
                let tx=db.transaction()?;
                tx.execute("DELETE FROM swarm_compute_placements WHERE assignment_id=?1 AND released=1",[id])?;
                tx.execute("INSERT INTO swarm_compute_reservation_ids VALUES(?1,?2) ON CONFLICT(assignment_id) DO UPDATE SET reservation_id=excluded.reservation_id",params![id,next])?;
                tx.execute("DELETE FROM swarm_compute_replacements WHERE assignment_id=?1",[id])?;
                tx.commit()?;Ok(())
            })?;
        }
        Ok(())
    }
    async fn reconcile_cancellation(&self, id: &str) -> Result<()> {
        ensure!(
            self.journal
                .observation(id, crate::runner::now())?
                .is_none(),
            "cannot release dispatched work as queued cancellation"
        );
        self.release(id).await?;
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            tx.execute(
                "DELETE FROM swarm_compute_replacements WHERE assignment_id=?1",
                [id],
            )?;
            tx.execute(
                "DELETE FROM swarm_compute_cancellations WHERE assignment_id=?1",
                [id],
            )?;
            tx.commit()?;
            Ok(())
        })
    }
    fn touch(&self, id: &str) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "UPDATE swarm_compute_placements SET renewed_at=?2 WHERE assignment_id=?1",
                params![id, i64::try_from(crate::runner::now())?],
            )?;
            Ok(())
        })
    }
    /// Whether dispatch of this assignment is waiting out a placement failure.
    pub fn deferred(&self, id: &str) -> Result<bool> {
        self.db.with_connection(|db| {
            Ok(db
                .query_row(
                    "SELECT retry_after_ms FROM swarm_dispatch_retries WHERE assignment_id=?1",
                    [id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
                .is_some_and(|after| {
                    after > i64::try_from(crate::runner::now()).unwrap_or(i64::MAX)
                }))
        })
    }
    /// Records a placement failure. Repeated failures back off up to 30
    /// seconds, so a missing package or unreachable host is not retried and
    /// logged every second.
    pub fn failed(&self, id: &str, error: &anyhow::Error) -> Result<()> {
        let kind = match error.downcast_ref::<super::SetupError>() {
            Some(super::SetupError::Endpoint) => "endpoint",
            Some(super::SetupError::Manager) => "manager",
            Some(super::SetupError::Package) => "package",
            Some(super::SetupError::Shell) => "shell",
            Some(super::SetupError::Image) => "image",
            Some(super::SetupError::Build) => "build",
            Some(super::SetupError::BuildPythonPackage) => "build_python_package",
            None if error
                .downcast_ref::<super::host::UndefinedContainer>()
                .is_some() =>
            {
                "container"
            }
            None => "other",
        };
        self.db.with_connection(|db| {
            let failures: i64 = db
                .query_row(
                    "SELECT failures FROM swarm_dispatch_retries WHERE assignment_id=?1",
                    [id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            // A single lost reply is replayed on the next pass. Only repeated
            // failures wait: 1, 2, 4 ... up to 30 seconds.
            let delay = if failures == 0 {
                0
            } else {
                1_000_u64
                    .saturating_mul(1 << (failures - 1).clamp(0, 5))
                    .min(PLACEMENT_BACKOFF_MS)
            };
            db.execute(
                "INSERT INTO swarm_dispatch_retries VALUES(?1,?2,?3,?4) ON CONFLICT(assignment_id)
                 DO UPDATE SET failures=excluded.failures,retry_after_ms=excluded.retry_after_ms,kind=excluded.kind",
                params![
                    id,
                    failures.saturating_add(1),
                    i64::try_from(crate::runner::now().saturating_add(delay))?,
                    kind
                ],
            )?;
            Ok(())
        })
    }
    /// Clears a recorded placement failure once placement proceeds or ends.
    pub fn recovered(&self, id: &str) -> Result<()> {
        self.db.with_connection(|db| {
            db.execute(
                "DELETE FROM swarm_dispatch_retries WHERE assignment_id=?1",
                [id],
            )?;
            Ok(())
        })
    }
    /// The setup problem currently preventing this assignment's placement.
    pub(crate) fn setup_failure(&self, id: &str) -> Result<Option<super::SetupError>> {
        Ok(self
            .db
            .with_connection(|db| placement_issue(db, id))?
            .and_then(|kind| match kind.as_str() {
                "endpoint" => Some(super::SetupError::Endpoint),
                "manager" => Some(super::SetupError::Manager),
                "package" => Some(super::SetupError::Package),
                "shell" => Some(super::SetupError::Shell),
                "image" => Some(super::SetupError::Image),
                "build" => Some(super::SetupError::Build),
                "build_python_package" => Some(super::SetupError::BuildPythonPackage),
                _ => None,
            }))
    }
    /// Renews the owner's reservation for dispatched, unfinished work about
    /// once a minute by repeating its original request. Undispatched
    /// placements renew themselves on every allocation pass. A renewal that
    /// cannot be delivered is retried on the next interval, not sooner, so an
    /// unreachable owner does not slow every pass.
    async fn renew_dispatched(&self) -> Result<()> {
        let now = crate::runner::now();
        let due: Vec<(String, String)> = self.db.with_connection(|db| {
            let mut q = db.prepare(
                "SELECT assignment_id,candidate FROM swarm_compute_placements
                 WHERE released=0 AND runtime_id IS NOT NULL AND renewed_at<?1",
            )?;
            Ok(q.query_map(
                [i64::try_from(now.saturating_sub(RENEW_INTERVAL_MS))?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?
            .collect::<Result<Vec<_>, _>>()?)
        })?;
        for (id, candidate) in due {
            let Some(observed) = self.journal.observation(&id, now)? else {
                continue;
            };
            if observed.completed {
                continue;
            }
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET renewed_at=?2 WHERE assignment_id=?1",
                    params![id, i64::try_from(now)?],
                )?;
                Ok(())
            })?;
            let candidate: Candidate = serde_json::from_str(&candidate)?;
            let reservation = Reservation {
                assignment_id: self.reservation_id(&id)?,
                workspace_id: observed.assignment.workspace_id,
                purpose: observed.assignment.purpose,
                resource: candidate.resource,
            };
            let _ = self
                .hosts
                .call(&candidate.host, Request::Reserve { reservation })
                .await;
        }
        Ok(())
    }
    pub async fn reap(&self) -> Result<()> {
        let cancellations = self.db.with_connection(|db| {
            let mut q = db.prepare("SELECT assignment_id FROM swarm_compute_cancellations")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let mut failure = None;
        for id in cancellations {
            if let Err(error) = self.reconcile_cancellation(&id).await {
                failure = Some(error);
            }
        }

        let replacements = self.db.with_connection(|db| {
            let mut q = db.prepare("SELECT assignment_id FROM swarm_compute_replacements r WHERE NOT EXISTS(SELECT 1 FROM swarm_compute_cancellations c WHERE c.assignment_id=r.assignment_id)")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        for id in replacements {
            if let Err(error) = self.reconcile_replacement(&id).await {
                failure = Some(error);
            }
        }

        self.renew_dispatched().await?;
        // A reserved placement that was never dispatched and that no pass has
        // asked for within the owner's pending window is abandoned: its turn
        // ended or its agent was cancelled. Release it here as well; the
        // owner has already reclaimed, or is about to reclaim, the capacity.
        let stale = i64::try_from(
            crate::runner::now().saturating_sub(super::host::PENDING_RESERVATION_MS),
        )?;
        let orphans: Vec<String> = self.db.with_connection(|db| {
            let mut q = db.prepare(
                "SELECT assignment_id FROM swarm_compute_placements
                 WHERE released=0 AND renewed_at>0 AND renewed_at<?1",
            )?;
            Ok(q.query_map([stale], |r| r.get(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        for id in orphans {
            if self
                .journal
                .observation(&id, crate::runner::now())?
                .is_none()
            {
                self.recovered(&id)?;
                // Retried on the next pass if the owner is unreachable.
                let _ = self.release(&id).await;
            }
        }
        let ids = self.db.with_connection(|db| {
            let mut q =
                db.prepare("SELECT assignment_id FROM swarm_compute_placements WHERE released=0")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        for id in ids {
            if self
                .journal
                .observation(&id, crate::runner::now())?
                .is_some_and(|o| o.completed)
                && let Err(error) = self.release(&id).await
                && failure.is_none()
            {
                failure = Some(error);
            }
        }
        if let Some(error) = failure {
            Err(error)
        } else {
            Ok(())
        }
    }
}
