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

pub fn eligible_hosts(
    inventory: &Inventory,
    selection: &Selection,
    workspace: &str,
    purpose: Purpose,
) -> Result<Vec<String>> {
    let cluster = match purpose {
        Purpose::Discovery => selection.discovery,
        Purpose::Validation => selection.validation,
    };
    let Some(id) = cluster else {
        return Ok(vec![LOCAL_HOST.into()]);
    };
    let cluster = inventory
        .clusters
        .iter()
        .find(|c| c.id == id)
        .context("selected compute cluster no longer exists")?;
    ensure!(
        match purpose {
            Purpose::Discovery => cluster.used_for.discovery,
            Purpose::Validation => cluster.used_for.validation,
        },
        "cluster is unavailable for requested purpose"
    );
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
        let host = match &member.id {
            MemberId::Server { id } => Some(id.clone()),
            MemberId::Vm { host, .. } => Some(host.clone()),
            MemberId::Container { id } => inventory
                .containers
                .iter()
                .find(|c| c.id == *id)
                .map(|c| c.host.clone()),
        };
        if let Some(host) = host {
            hosts.push(host);
        }
    }
    hosts.sort();
    hosts.dedup();
    Ok(hosts)
}

/// Server membership includes its resources; explicit VM/container membership
/// includes only those resources. Local Only includes local infrastructure.
pub fn candidates(
    inventory: &Inventory,
    selection: &Selection,
    workspace: &str,
    purpose: Purpose,
    mut snapshots: Vec<(String, Snapshot)>,
) -> Result<Vec<Candidate>> {
    let hosts = eligible_hosts(inventory, selection, workspace, purpose)?;
    snapshots.retain(|(host, _)| hosts.contains(host));
    snapshots.sort_by(|(a, x), (b, y)| {
        y.memory_available
            .cmp(&x.memory_available)
            .then(y.disk_available.cmp(&x.disk_available))
            .then(a.cmp(b))
    });
    let cluster = match purpose {
        Purpose::Discovery => selection.discovery,
        Purpose::Validation => selection.validation,
    }
    .and_then(|id| inventory.clusters.iter().find(|c| c.id == id));
    let mut result = Vec::new();
    for (host, snapshot) in snapshots {
        let all = cluster.is_none_or(|c| {
            c.members
                .iter()
                .any(|m| matches!(&m.id, MemberId::Server { id } if id == &host))
        });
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
                || !match purpose {
                    Purpose::Discovery => vm.discovery,
                    Purpose::Validation => vm.validation,
                }
            {
                continue;
            }
            if all
                || cluster.is_some_and(|c| {
                    c.members.iter().any(
                    |m| matches!(&m.id, MemberId::Vm { host: h, id } if h == &host && id == &vm.id),
                )
                })
            {
                result.push(Candidate {
                    host: host.clone(),
                    resource: Resource::Vm { id: vm.id },
                });
            }
        }
        let mut containers = inventory
            .containers
            .iter()
            .filter(|c| c.host == host)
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
            if all
                || cluster.is_some_and(|c| {
                    c.members
                        .iter()
                        .any(|m| matches!(&m.id, MemberId::Container { id } if *id == container.id))
                })
            {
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

pub const MIGRATION: &str = "
CREATE TABLE swarm_compute_placements(assignment_id TEXT PRIMARY KEY, candidate TEXT NOT NULL, runtime_id TEXT, runner_id TEXT, released INTEGER NOT NULL DEFAULT 0);
CREATE TABLE swarm_compute_runners(host TEXT NOT NULL,runtime_id TEXT NOT NULL,runner_id TEXT NOT NULL,PRIMARY KEY(host,runtime_id));
CREATE TABLE swarm_compute_bootstraps(runner_id TEXT PRIMARY KEY,document TEXT NOT NULL);
CREATE TABLE swarm_compute_instances(id TEXT PRIMARY KEY,owner TEXT NOT NULL,resource_key TEXT NOT NULL,resource TEXT NOT NULL,prepared INTEGER NOT NULL DEFAULT 0,attempted INTEGER NOT NULL DEFAULT 0);
CREATE TABLE swarm_compute_slots(owner TEXT NOT NULL,assignment_id TEXT NOT NULL,runtime_id TEXT NOT NULL,request TEXT NOT NULL,released INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(owner,assignment_id));
";

#[derive(Clone)]
pub struct Allocator {
    pub db: HostDatabase,
    pub journal: crate::runner::Journal,
    pub hosts: Arc<dyn Hosts>,
}
impl Allocator {
    pub fn new(
        db: HostDatabase,
        journal: crate::runner::Journal,
        hosts: Arc<dyn Hosts>,
    ) -> Result<Self> {
        super::memory::migrate(&db)?;
        Ok(Self { db, journal, hosts })
    }
    pub async fn allocate(&self, assignment: &Assignment) -> Result<Option<String>> {
        let override_cluster = self.db.with_connection(|db| {
            beale_swarm::store::assignment_cluster(db, &assignment.lease.assignment_id)
        })?;
        let selection = match override_cluster {
            Some(cluster) => Selection::for_purpose(cluster, assignment.purpose),
            None => self.db.session_compute(&assignment.session_id)?,
        };
        self.allocate_with_selection(assignment, &selection).await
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
        let saved: Option<(String, Option<String>, bool)> = self.db.with_connection(|db| Ok(db.query_row("SELECT candidate,runtime_id,released FROM swarm_compute_placements WHERE assignment_id=?1", [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?))?;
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
        for candidate in choices.drain(..) {
            // Validate the host-wide return route before provisioning anything.
            let endpoint = self.hosts.endpoint(&candidate.host, &candidate.resource)?;
            let candidate:Candidate=self.db.with_connection(|db| { db.execute("INSERT OR IGNORE INTO swarm_compute_placements(assignment_id,candidate) VALUES(?1,?2)", params![id,serde_json::to_string(&candidate)?])?;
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
                    "UPDATE swarm_compute_placements SET runtime_id=?2 WHERE assignment_id=?1",
                    params![id, runtime_id],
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
            let runner: Option<String> = self.db.with_connection(|db| Ok(db.query_row("SELECT runner_id FROM swarm_compute_runners WHERE host=?1 AND runtime_id=?2",params![candidate.host,runtime_id],|r|r.get(0)).optional()?))?;
            let runner = if let Some(runner) = runner {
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
            };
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
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE swarm_compute_placements SET runner_id=?2 WHERE assignment_id=?1",
                    params![id, runner],
                )?;
                Ok(())
            })?;
            return Ok(self.journal.ready(&runner)?.then_some(runner));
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
    fn reservation_id(&self, id: &str) -> Result<String> {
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
