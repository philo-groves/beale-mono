//! Resource-owner reservations and launch receipts. The canonical execution
//! owner releases a reconciled worker and renews its reservations while it
//! still wants them; a reservation that stops being renewed is reclaimed.
use super::{SetupError, allocation::Hosts, launch::NativeLauncher};
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm::MessagePriority;
use beale_contracts::{
    compute::{ContainerEngine, LOCAL_HOST},
    runner::{Bootstrap, Purpose},
    swarm_compute::*,
};
use beale_fleet::{FleetCoordinationStore, FleetStore};
use beale_storage::{
    HostDatabase,
    rusqlite::{Connection, OptionalExtension, params},
};
use futures_util::future::BoxFuture;
use std::{net::SocketAddr, path::PathBuf, sync::Arc};

// Reservation lifecycle. Reserving again with the same identity renews a
// reservation; the origin does so while it is placing work and periodically
// while dispatched work runs. A reservation that stops being renewed belongs
// to an origin that gave up, crashed or was removed, and is reclaimed here.
pub const LIFECYCLE_MIGRATION: &str = "
ALTER TABLE swarm_compute_slots ADD COLUMN renewed_at INTEGER NOT NULL DEFAULT 0;
UPDATE swarm_compute_slots SET renewed_at=CAST(strftime('%s','now') AS INTEGER)*1000;
ALTER TABLE swarm_compute_instances ADD COLUMN ready INTEGER NOT NULL DEFAULT 0;
UPDATE swarm_compute_instances SET ready=1 WHERE EXISTS(SELECT 1 FROM swarm_compute_slots s
 WHERE s.runtime_id=swarm_compute_instances.id AND s.dispatched_at IS NOT NULL);
ALTER TABLE swarm_compute_placements ADD COLUMN renewed_at INTEGER NOT NULL DEFAULT 0;
UPDATE swarm_compute_placements SET renewed_at=CAST(strftime('%s','now') AS INTEGER)*1000;
CREATE TABLE swarm_dispatch_retries(assignment_id TEXT PRIMARY KEY,failures INTEGER NOT NULL,retry_after_ms INTEGER NOT NULL,kind TEXT NOT NULL);
";
pub const SHOUT_MIGRATION: &str = "
CREATE TABLE swarm_compute_shouts(
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    resource_key TEXT NOT NULL,
    owner TEXT NOT NULL,
    assignment_id TEXT NOT NULL,
    operation_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    role TEXT NOT NULL,
    message TEXT NOT NULL,
    posted_at_ms INTEGER NOT NULL,
    UNIQUE(owner,assignment_id,operation_id)
);
CREATE INDEX swarm_compute_shouts_resource ON swarm_compute_shouts(resource_key,sequence);
";
pub const SHOUT_PRIORITY_MIGRATION: &str = "ALTER TABLE swarm_compute_shouts ADD COLUMN priority TEXT NOT NULL DEFAULT 'standard' CHECK(priority IN ('standard','urgent'));";
fn shout_area(db: &Connection, runtime_id: &str) -> Result<String> {
    let (key, encoded): (String, String) = db.query_row(
        "SELECT resource_key,resource FROM swarm_compute_instances WHERE id=?1",
        [runtime_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let resource: Resource = serde_json::from_str(&encoded)?;
    Ok(
        if matches!(resource, Resource::Container { definition } if definition.allow_auto_scaling) {
            format!("instance:{runtime_id}")
        } else {
            key
        },
    )
}
/// An undispatched reservation is renewed on every placement pass.
pub(super) const PENDING_RESERVATION_MS: u64 = 10 * 60 * 1000;
/// Dispatched work is renewed about once a minute by a reachable origin. Its
/// guest cannot make progress without that origin, so an hour of silence means
/// the work is lost there and its capacity can be reused here.
pub(super) const DISPATCHED_RESERVATION_MS: u64 = 60 * 60 * 1000;
const RELEASE_RECORD_MS: u64 = 24 * 60 * 60 * 1000;

/// Reclaims reservations that are no longer renewed and runtime records that
/// nothing can use. Runs inside the reservation transaction.
fn sweep(db: &beale_storage::rusqlite::Connection, now: u64) -> Result<()> {
    let before = |age: u64| i64::try_from(now.saturating_sub(age));
    db.execute(
        "DELETE FROM swarm_compute_slots WHERE released=0 AND dispatched_at IS NULL AND renewed_at<?1",
        [before(PENDING_RESERVATION_MS)?],
    )?;
    db.execute(
        "DELETE FROM swarm_compute_slots WHERE released=0 AND dispatched_at IS NOT NULL AND renewed_at<?1",
        [before(DISPATCHED_RESERVATION_MS)?],
    )?;
    db.execute(
        "DELETE FROM swarm_compute_slots WHERE released=1 AND renewed_at<?1",
        [before(RELEASE_RECORD_MS)?],
    )?;
    const UNUSED: &str = "NOT EXISTS(SELECT 1 FROM swarm_compute_slots s WHERE s.runtime_id=swarm_compute_instances.id AND s.released=0)";
    // A launched runner may be connected but still have no activity when its
    // first assignment is released. Only a launch explicitly reported as
    // NotStarted may be retried; lack of a slot is not proof it exited.
    db.execute(
        &format!("DELETE FROM swarm_compute_instances WHERE prepared=0 AND attempted=0 AND ready=0 AND {UNUSED}"),
        [],
    )?;
    Ok(())
}

/// Marks a launch failure that happened before any guest process could have
/// been spawned. Only these failures may be launched again; every other
/// failure stays an ambiguous startup that is never repeated automatically.
#[derive(Clone, Copy, Debug)]
pub struct NotStarted;
impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("guest process was not started")
    }
}
impl std::error::Error for NotStarted {}

pub trait Launcher: Send + Sync {
    fn host_memory(&self, root: &std::path::Path) -> (u64, u64) {
        let memory = beale_fleet::system_resources(root);
        (memory.memory_total_bytes, memory.memory_available_bytes)
    }
    fn memory<'a>(
        &'a self,
        _id: &'a str,
        _resource: &'a Resource,
    ) -> BoxFuture<'a, Result<Option<super::memory::Usage>>> {
        Box::pin(async { Ok(None) })
    }
    /// True only when the owning infrastructure proves the old process cannot run.
    fn stopped<'a>(&'a self, _id: &'a str, _resource: &'a Resource) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn prepare<'a>(&'a self, id: &'a str, resource: &'a Resource) -> BoxFuture<'a, Result<()>>;
    fn launch<'a>(
        &'a self,
        id: &'a str,
        resource: &'a Resource,
        bootstrap: Bootstrap,
    ) -> BoxFuture<'a, Result<()>>;
}
/// Serializes guest setup per runtime. Different runtimes prepare and launch
/// concurrently, so one slow image build does not delay every other guest.
#[derive(Clone, Default)]
pub struct Effects(
    Arc<std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
);
impl Effects {
    async fn lock(&self, runtime_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            // Entries no one else holds are dropped as the map is visited.
            locks.retain(|_, lock| Arc::strong_count(lock) > 1);
            locks.entry(runtime_id.to_owned()).or_default().clone()
        };
        lock.lock_owned().await
    }
}
/// A peer or this host asked for a container this app server does not define.
#[derive(Debug)]
pub struct UndefinedContainer;
impl std::fmt::Display for UndefinedContainer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("container is not defined on its app server")
    }
}
impl std::error::Error for UndefinedContainer {}

#[derive(Clone)]
pub struct Host {
    pub db: HostDatabase,
    pub root: PathBuf,
    pub launcher: Arc<dyn Launcher>,
    pub effects: Effects,
    pub memory_poll: Arc<tokio::sync::Mutex<()>>,
}
impl Host {
    pub fn native(db: HostDatabase, root: PathBuf) -> Result<Self> {
        super::memory::migrate(&db)?;
        Ok(Self {
            launcher: Arc::new(NativeLauncher::new(root.clone())),
            db,
            root,
            effects: Default::default(),
            memory_poll: Arc::new(tokio::sync::Mutex::new(())),
        })
    }
    async fn snapshot(&self, owner: &str) -> Result<Snapshot> {
        let resources = beale_fleet::system_resources(&self.root);
        let mut machines = Vec::new();
        for vm in beale_fleet::virtual_machine_inventory()
            .await
            .unwrap_or_default()
        {
            let settings = self.db.virtual_machine_settings(&vm.id)?;
            if settings.enabled && settings.registered {
                machines.push(Machine {
                    id: vm.id,
                    max_concurrent_agents: settings.max_concurrent_agents,
                    discovery: settings.used_for.discovery,
                    validation: settings.used_for.validation,
                    all_workspaces: settings.all_workspaces,
                    workspace_ids: settings.workspace_ids,
                });
            }
        }
        Ok(Snapshot {
            memory_available: resources.memory_available_bytes,
            disk_available: resources.disk_available_bytes,
            machines,
            warm_resources:self.db.with_connection(|db| {let mut q=db.prepare("SELECT DISTINCT resource_key FROM swarm_compute_instances WHERE owner=?1 AND prepared=1")?;Ok(q.query_map([owner],|r|r.get(0))?.collect::<Result<Vec<_>,_>>()?)})?,
        })
    }
    pub async fn call(&self, owner: &str, request: Request) -> Result<Response> {
        self.call_owning(owner, request, &|container| {
            container.host_ids().contains(&LOCAL_HOST)
        })
        .await
    }
    /// `owned` selects the inventory containers this app server defines. It is
    /// a parameter only so one test database can stand in for several hosts.
    pub(super) async fn call_owning(
        &self,
        owner: &str,
        request: Request,
        owned: &(dyn Fn(&beale_contracts::compute::Container) -> bool + Sync),
    ) -> Result<Response> {
        ensure!(
            beale_contracts::swarm::identifier(owner),
            "invalid compute owner"
        );
        match request {
            Request::Snapshot => Ok(Response::Snapshot(self.snapshot(owner).await?)),
            Request::Topology => Ok(Response::Topology {
                instances: self.instances(owner)?,
            }),
            Request::Reserve { mut reservation } => {
                ensure!(
                    beale_contracts::swarm::identifier(&reservation.assignment_id)
                        && beale_contracts::swarm::identifier(&reservation.workspace_id),
                    "invalid reservation identity"
                );
                // Replay does not depend on current inventory or lowered limits.
                if let Some(response) = self.replay(owner, &reservation)? {
                    return Ok(response);
                }
                let (limit, scale) = match &mut reservation.resource {
                    Resource::Vm { id } => {
                        ensure!(
                            beale_fleet::virtual_machine_inventory()
                                .await?
                                .iter()
                                .any(|m| &m.id == id),
                            "VM unavailable"
                        );
                        let s = self.db.virtual_machine_settings(id)?;
                        ensure!(
                            s.enabled
                                && s.registered
                                && (s.all_workspaces
                                    || s.workspace_ids.contains(&reservation.workspace_id))
                                && match reservation.purpose {
                                    Purpose::Discovery => s.used_for.discovery,
                                    Purpose::Validation => s.used_for.validation,
                                },
                            "VM unavailable for workspace or purpose"
                        );
                        (s.max_concurrent_agents, false)
                    }
                    Resource::Container { definition } => {
                        // The owner decides what it builds and runs. Only the
                        // requested identity is taken from the caller; the
                        // image, Dockerfile and limits are this app server's.
                        let own = self
                            .db
                            .compute_inventory()?
                            .inventory
                            .containers
                            .into_iter()
                            .find(|own| own.id == definition.id && owned(own))
                            .context(UndefinedContainer)?;
                        let limits = (own.max_concurrent_agents, own.allow_auto_scaling);
                        *definition = own;
                        limits
                    }
                };
                let budget = self.memory_budget(&reservation.resource).await?;
                self.reserve_budget(owner, &reservation, limit, scale, budget)
            }
            Request::Stopped { runtime_id } => {
                let (resource, _, attempted) = self.instance(owner, &runtime_id)?;
                Ok(Response::Stopped {
                    stopped: attempted && self.launcher.stopped(&runtime_id, &resource).await?,
                })
            }
            request @ (Request::Prepare { .. }
            | Request::Launch { .. }
            | Request::RecoverStopped { .. }) => {
                // Guest setup runs to completion even when the caller stops
                // waiting: a peer's request timeout must not kill an image
                // build or cut a process launch short. A repeated request
                // waits on the same runtime and then observes its result.
                let host = self.clone();
                let owner = owner.to_owned();
                tokio::spawn(async move { host.effect(&owner, request).await })
                    .await
                    .context("guest startup task failed")?
            }
            Request::Dispatched { assignment_id } => {
                self.db.with_connection(|db| {
                    let now = i64::try_from(crate::runner::now())?;
                    db.execute("UPDATE swarm_compute_slots SET dispatched_at=coalesce(dispatched_at,?3),renewed_at=?3 WHERE owner=?1 AND assignment_id=?2",params![owner,assignment_id,now])?;
                    // Guest activity proves this runtime's runner started.
                    db.execute("UPDATE swarm_compute_instances SET ready=1 WHERE id=(SELECT runtime_id FROM swarm_compute_slots WHERE owner=?1 AND assignment_id=?2 AND released=0)",params![owner,assignment_id])?;
                    Ok(())
                })?;
                Ok(Response::Recorded)
            }
            Request::Release { assignment_id } => {
                ensure!(
                    beale_contracts::swarm::identifier(&assignment_id),
                    "invalid assignment identity"
                );
                self.db.with_connection(|db| {
                    // Tombstone also fences a delayed first reservation request.
                    db.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,released,renewed_at) VALUES(?1,?2,'','',1,?3) ON CONFLICT(owner,assignment_id) DO UPDATE SET released=1,renewed_at=?3",params![owner,assignment_id,i64::try_from(crate::runner::now())?])?;Ok(())
                })?;
                Ok(Response::Released)
            }
            Request::ShoutPost {
                priority,
                assignment_id,
                operation_id,
                agent_id,
                role,
                message,
            } => self.shout_post(
                owner,
                &assignment_id,
                &operation_id,
                &agent_id,
                &role,
                &message,
                priority,
            ),
            Request::ShoutRead {
                priority,
                assignment_id,
                after_sequence,
                limit,
            } => self.shout_read(owner, &assignment_id, after_sequence, limit, priority),
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn shout_post(
        &self,
        owner: &str,
        assignment_id: &str,
        operation_id: &str,
        agent_id: &str,
        role: &str,
        message: &str,
        priority: MessagePriority,
    ) -> Result<Response> {
        ensure!(
            [assignment_id, operation_id, agent_id]
                .iter()
                .all(|id| beale_contracts::swarm::identifier(id))
                && beale_contracts::swarm::text(role, 80)
                && beale_contracts::swarm::text(
                    message,
                    beale_contracts::swarm::MAX_BOARD_MESSAGE_BYTES
                ),
            "invalid resource Shout"
        );
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            let prior: Option<(i64, String, String, String,String)> = tx.query_row(
                "SELECT sequence,agent_id,role,message,priority FROM swarm_compute_shouts WHERE owner=?1 AND assignment_id=?2 AND operation_id=?3",
                params![owner, assignment_id, operation_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?,row.get(4)?)),
            ).optional()?;
            let sequence = if let Some((sequence, old_agent, old_role, old_message,old_priority)) = prior {
                ensure!(old_agent == agent_id && old_role == role && old_message == message && old_priority == priority.key(), "resource Shout identity conflict");
                sequence
            } else {
                let runtime_id: String = tx.query_row(
                    "SELECT runtime_id FROM swarm_compute_slots WHERE owner=?1 AND assignment_id=?2 AND released=0 AND dispatched_at IS NOT NULL",
                    params![owner, assignment_id],
                    |row| row.get(0),
                ).context("resource Shout author has no active reservation")?;
                let area = shout_area(&tx, &runtime_id)?;
                tx.execute(
                    "INSERT INTO swarm_compute_shouts(resource_key,owner,assignment_id,operation_id,agent_id,role,message,posted_at_ms,priority) VALUES(?1,?2,?3,?4,?5,?6,?7,unixepoch('now')*1000,?8)",
                    params![area, owner, assignment_id, operation_id, agent_id, role, message,priority.key()],
                )?;
                tx.last_insert_rowid()
            };
            tx.commit()?;
            Ok(Response::ShoutPosted { message: beale_contracts::swarm::BoardMessage {
                priority,
                sequence: u64::try_from(sequence)?,
                from_agent_id: agent_id.to_owned(),
                from_role: role.to_owned(),
                recipient_agent_id: None,
                reply_to_sequence: None,
                message: message.to_owned(),
            }})
        })
    }
    fn shout_read(
        &self,
        owner: &str,
        assignment_id: &str,
        after_sequence: u64,
        limit: usize,
        priority: Option<MessagePriority>,
    ) -> Result<Response> {
        ensure!(
            beale_contracts::swarm::identifier(assignment_id)
                && (1..=beale_contracts::swarm::MAX_BOARD_PAGE).contains(&limit)
                && after_sequence <= i64::MAX as u64,
            "invalid resource Shout reader"
        );
        self.db.with_connection(|db| {
            let runtime_id: String = db.query_row(
                "SELECT runtime_id FROM swarm_compute_slots WHERE owner=?1 AND assignment_id=?2 AND released=0 AND dispatched_at IS NOT NULL",
                params![owner, assignment_id],
                |row| row.get(0),
            ).context("resource Shout reader has no active reservation")?;
            let area = shout_area(db, &runtime_id)?;
            let descending = after_sequence == 0 && priority.is_none();
            let direction = if descending { "DESC" } else { "ASC" };
            let sql = format!("SELECT sequence,agent_id,role,message,priority FROM swarm_compute_shouts WHERE resource_key=?1
                   AND NOT (owner=?2 AND assignment_id=?3)
                   AND posted_at_ms>=unixepoch('now')*1000-600000
                   AND (?4=0 OR sequence>?4)
                   AND (?6 IS NULL OR priority=?6)
                 ORDER BY sequence {direction} LIMIT ?5");
            let mut statement = db.prepare(&sql)?;
            let rows = statement.query_map(params![area, owner, assignment_id, i64::try_from(after_sequence)?, i64::try_from(limit + 1)?, priority.map(MessagePriority::key)], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?,row.get::<_,String>(4)?))
            })?.collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > limit;
            let mut messages = rows.into_iter().take(limit).map(|item| {
                let (sequence, agent_id, role, message,priority) = item;
                Ok(beale_contracts::swarm::BoardMessage {
                    priority:MessagePriority::from_key(&priority).context("invalid Shout priority")?,
                    sequence: u64::try_from(sequence)?,
                    from_agent_id: agent_id,
                    from_role: role,
                    recipient_agent_id: None,
                    reply_to_sequence: None,
                    message,
                })
            }).collect::<Result<Vec<_>>>()?;
            if descending { messages.reverse(); }
            let next_sequence = messages.last().map_or(after_sequence, |message| message.sequence);
            Ok(Response::Shouts { page: beale_contracts::swarm::BoardPage { messages, next_sequence, has_more } })
        })
    }
    async fn effect(&self, owner: &str, request: Request) -> Result<Response> {
        match request {
            Request::Prepare { runtime_id } => {
                let _guard = self.effects.lock(&runtime_id).await;
                let (resource, prepared, attempted) = self.instance(owner, &runtime_id)?;
                if !prepared {
                    ensure!(!attempted, "unresolved guest startup");
                    self.launcher.prepare(&runtime_id, &resource).await?;
                    self.db.with_connection(|db| {
                        db.execute(
                            "UPDATE swarm_compute_instances SET prepared=1 WHERE id=?1",
                            [&runtime_id],
                        )?;
                        Ok(())
                    })?;
                }
                Ok(Response::Prepared { attempted })
            }
            Request::Launch {
                runtime_id,
                bootstrap,
            } => {
                let _guard = self.effects.lock(&runtime_id).await;
                let (resource, prepared, attempted) = self.instance(owner, &runtime_id)?;
                ensure!(prepared, "guest is not prepared");
                if !attempted {
                    ensure!(
                        bootstrap.expires_at_ms > crate::runner::now(),
                        "guest enrollment expired before launch"
                    );
                    // Never repeat an ambiguous process spawn after host restart.
                    self.db.with_connection(|db| {
                        db.execute(
                            "UPDATE swarm_compute_instances SET attempted=1 WHERE id=?1",
                            [&runtime_id],
                        )?;
                        Ok(())
                    })?;
                    if let Err(error) = self
                        .launcher
                        .launch(&runtime_id, &resource, bootstrap)
                        .await
                    {
                        if error.downcast_ref::<NotStarted>().is_some() {
                            // Nothing was spawned, so the next request may
                            // launch this runtime again.
                            self.db.with_connection(|db| {
                                db.execute(
                                    "UPDATE swarm_compute_instances SET attempted=0 WHERE id=?1",
                                    [&runtime_id],
                                )?;
                                Ok(())
                            })?;
                        }
                        return Err(error);
                    }
                }
                Ok(Response::Launched)
            }
            Request::RecoverStopped { runtime_id } => {
                let _guard = self.effects.lock(&runtime_id).await;
                let (resource, _, attempted) = self.instance(owner, &runtime_id)?;
                ensure!(attempted, "guest has not been launched");
                ensure!(
                    self.launcher.stopped(&runtime_id, &resource).await?,
                    "guest termination is unconfirmed"
                );
                self.db.with_connection(|db| {
                    db.execute(
                        "UPDATE swarm_compute_instances SET prepared=0,attempted=0,ready=0 WHERE id=?1 AND owner=?2",
                        params![runtime_id, owner],
                    )?;
                    Ok(())
                })?;
                Ok(Response::Recovered)
            }
            _ => anyhow::bail!("not a guest startup request"),
        }
    }
    fn instance(&self, owner: &str, id: &str) -> Result<(Resource, bool, bool)> {
        self.db.with_connection(|db| {
            let (resource,prepared,attempted):(String,bool,bool)=db.query_row("SELECT resource,prepared,attempted FROM swarm_compute_instances WHERE id=?1 AND owner=?2",params![id,owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            Ok((serde_json::from_str(&resource)?,prepared,attempted))
        })
    }
    fn instances(&self, owner: &str) -> Result<Vec<Instance>> {
        let rows = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT id,resource,prepared FROM swarm_compute_instances WHERE owner=?1 ORDER BY rowid",
            )?;
            let rows = query.query_map([owner], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, bool>(2)?))
            })?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        rows.into_iter()
            .map(|(id, encoded, prepared)| {
                let resource: Resource = serde_json::from_str(&encoded)?;
                let max_concurrent_agents = match &resource {
                    Resource::Vm { id } => {
                        self.db.virtual_machine_settings(id)?.max_concurrent_agents
                    }
                    Resource::Container { definition } => definition.max_concurrent_agents,
                };
                Ok(Instance {
                    id,
                    resource_key: resource.key(),
                    max_concurrent_agents,
                    prepared,
                })
            })
            .collect()
    }
    fn replay(&self, owner: &str, request: &Reservation) -> Result<Option<Response>> {
        self.db.with_connection(|db| replay(db, owner, request))
    }
    #[cfg(test)]
    pub(super) fn reserve(
        &self,
        owner: &str,
        request: &Reservation,
        limit: u32,
        scale: bool,
    ) -> Result<Response> {
        self.reserve_budget(
            owner,
            request,
            limit,
            scale,
            super::memory::Budget {
                available: 1024 * super::memory::GIB,
                headroom: 0,
                worker: super::memory::GIB,
            },
        )
    }
    pub(super) fn reserve_budget(
        &self,
        owner: &str,
        request: &Reservation,
        limit: u32,
        scale: bool,
        budget: super::memory::Budget,
    ) -> Result<Response> {
        ensure!(limit > 0, "resource has no capacity");
        let scale = scale && matches!(request.resource, Resource::Container { .. });
        self.db.with_connection(|db| {
            let tx=db.transaction_with_behavior(beale_storage::rusqlite::TransactionBehavior::Immediate)?;
            if let Some(response)=replay(&tx,owner,request)? {tx.commit()?;return Ok(response);}
            sweep(&tx,crate::runner::now())?;
            if !budget.fits(super::memory::pending(&tx)?) {return Ok(Response::MemoryPressure);}
            let key=request.resource.key();
            let mut query=tx.prepare("SELECT i.id,i.owner,(SELECT count(*) FROM swarm_compute_slots s WHERE s.runtime_id=i.id AND released=0),i.resource FROM swarm_compute_instances i WHERE resource_key=?1 ORDER BY i.rowid")?;
            let instances=query.query_map([&key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,u32>(2)?,r.get::<_,String>(3)?)))?.collect::<Result<Vec<_>,_>>()?;
            drop(query);
            // VM capacity spans all origin runners on that physical VM. A
            // non-scaling container template is likewise one shared capacity.
            let occupied:u64=instances.iter().map(|(_,_,n,_)|u64::from(*n)).sum();
            if !scale && occupied>=u64::from(limit) {return Ok(Response::Full);}
            let mut runtime=None;
            for (id,origin,count,encoded) in &instances {
                let old:Resource=serde_json::from_str(encoded)?;
                if origin==owner && *count<limit && reusable(&old,&request.resource) {runtime=Some(id.clone());break;}
            }
            if runtime.is_none() && !scale && matches!(request.resource,Resource::Container {..}) {
                // A superseded definition blocks reuse only while its work is
                // still running. Unused records of it are dropped; their warm
                // container stays operator-managed like any other idle guest.
                for (id,_,count,encoded) in &instances {
                    if serde_json::from_str::<Resource>(encoded).is_ok_and(|old|reusable(&old,&request.resource)) {continue;}
                    ensure!(*count==0,"container configuration changed; its running work must finish before the new definition is used");
                    tx.execute("DELETE FROM swarm_compute_instances WHERE id=?1",[id])?;
                }
            }
            let runtime=if let Some(id)=runtime {id} else {
                let id=uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO swarm_compute_instances(id,owner,resource_key,resource) VALUES(?1,?2,?3,?4)",params![id,owner,key,serde_json::to_string(&request.resource)?])?;
                id
            };
            tx.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,memory_bytes,renewed_at) VALUES(?1,?2,?3,?4,?5,?6)",params![owner,request.assignment_id,runtime,serde_json::to_string(request)?,i64::try_from(budget.worker)?,i64::try_from(crate::runner::now())?])?;
            tx.commit()?;Ok(Response::Reserved {runtime_id:runtime})
        })
    }
}
fn reusable(old: &Resource, new: &Resource) -> bool {
    match (old, new) {
        (Resource::Vm { id: a }, Resource::Vm { id: b }) => a == b,
        (Resource::Container { definition: a }, Resource::Container { definition: b }) => {
            a.id == b.id
                && a.engine == b.engine
                && a.image == b.image
                && a.allow_auto_scaling == b.allow_auto_scaling
        }
        _ => false,
    }
}

fn replay(
    db: &beale_storage::rusqlite::Connection,
    owner: &str,
    request: &Reservation,
) -> Result<Option<Response>> {
    let prior:Option<(String,String,bool)>=db.query_row("SELECT runtime_id,request,released FROM swarm_compute_slots WHERE owner=?1 AND assignment_id=?2",params![owner,request.assignment_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    if let Some((runtime_id, old, released)) = prior {
        ensure!(!released, "reservation is released");
        // A container is identified by its ID alone: the owner's definition
        // is recorded here, and the caller's copy of it may differ or change.
        let old: Reservation = serde_json::from_str(&old)?;
        ensure!(
            old.assignment_id == request.assignment_id
                && old.workspace_id == request.workspace_id
                && old.purpose == request.purpose
                && old.resource.key() == request.resource.key(),
            "reservation identity conflict"
        );
        // Repeating a reservation renews it.
        db.execute(
            "UPDATE swarm_compute_slots SET renewed_at=?3 WHERE owner=?1 AND assignment_id=?2",
            params![
                owner,
                request.assignment_id,
                i64::try_from(crate::runner::now())?
            ],
        )?;
        Ok(Some(Response::Reserved { runtime_id }))
    } else {
        Ok(None)
    }
}

#[derive(Clone)]
pub struct NetworkHosts {
    pub local: Host,
    pub origin: String,
    pub endpoint: String,
    pub client: reqwest::Client,
}
impl NetworkHosts {
    pub fn new(local: Host, endpoint: String) -> Result<Self> {
        let origin = FleetCoordinationStore::open(local.db.clone())?.host_id()?;
        Ok(Self {
            local,
            origin,
            endpoint,
            client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(3))
                .timeout(std::time::Duration::from_secs(30 * 60))
                .build()?,
        })
    }
}
fn local_docker_endpoint(host: &str, resource: &Resource, listen: &str) -> Option<String> {
    if !cfg!(windows)
        || host != LOCAL_HOST
        || !matches!(resource, Resource::Container { definition } if definition.engine == ContainerEngine::Docker)
    {
        return None;
    }
    let address: SocketAddr = listen.parse().ok()?;
    if address.ip().to_string() != "127.0.0.1" || address.port() == 0 {
        return None;
    }
    Some(format!(
        "ws://host.docker.internal:{}{}",
        address.port(),
        beale_contracts::runner::CONNECT_PATH
    ))
}
impl Hosts for NetworkHosts {
    fn call<'a>(&'a self, host: &'a str, request: Request) -> BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if host == beale_contracts::compute::LOCAL_HOST {
                return self.local.call(&self.origin, request).await;
            }
            let peer = FleetCoordinationStore::open(self.local.db.clone())?
                .peer(host)?
                .filter(|p| p.enabled)
                .context("compute app server is unavailable")?;
            // The owner uses its own definition; Dockerfile source stays here.
            let request = match request {
                Request::Reserve { mut reservation } => {
                    if let Resource::Container { definition } = &mut reservation.resource {
                        definition.dockerfile = None;
                    }
                    Request::Reserve { reservation }
                }
                request => request,
            };
            let seconds = match &request {
                // Cold source builds and image preparation can run on a peer.
                Request::Prepare { .. } => 30 * 60,
                Request::Launch { .. } | Request::RecoverStopped { .. } => 120,
                Request::Stopped { .. } => 45,
                _ => 5,
            };
            let response = self
                .client
                .post(format!("{}{}", peer.endpoint.trim_end_matches('/'), PATH))
                .bearer_auth(&peer.control_token)
                .timeout(std::time::Duration::from_secs(seconds))
                .json(&Envelope {
                    version: VERSION,
                    request,
                })
                .send()
                .await?;
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                return Err(UndefinedContainer.into());
            }
            let mut response = response.error_for_status()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    bytes.len() + chunk.len() <= MAX_BYTES,
                    "compute response exceeds limit"
                );
                bytes.extend_from_slice(&chunk);
            }
            Ok(serde_json::from_slice(&bytes)?)
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        let endpoint = if self.endpoint.is_empty() {
            let listen = std::env::var("BEALE_V2_APP_SERVER_ADDR")
                .unwrap_or_else(|_| beale_contracts::DEFAULT_LOCAL_ADDR.to_owned());
            local_docker_endpoint(host, resource, &listen).ok_or(SetupError::Endpoint)?
        } else {
            self.endpoint.clone()
        };
        let url = reqwest::Url::parse(&endpoint).map_err(|_| SetupError::Endpoint)?;
        ensure!(
            matches!(url.scheme(), "ws" | "wss")
                && url.host_str().is_some()
                && url.path() == beale_contracts::runner::CONNECT_PATH
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            SetupError::Endpoint
        );
        Ok(url.to_string())
    }
}

pub fn router(host: Host, master: String) -> axum::Router {
    axum::Router::new()
        .route(PATH, axum::routing::post(handle))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_BYTES))
        .with_state((host, master))
}
async fn handle(
    axum::extract::State((host, master)): axum::extract::State<(Host, String)>,
    headers: axum::http::HeaderMap,
    axum::Json(envelope): axum::Json<Envelope>,
) -> Result<axum::Json<Response>, axum::http::StatusCode> {
    use axum::http::StatusCode;
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let peers = FleetCoordinationStore::open(host.db.clone())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let owner = if token.len() == master.len()
        && token
            .bytes()
            .zip(master.bytes())
            .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
            == 0
    {
        peers
            .host_id()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    } else {
        let label = beale_storage::fleet_pairing::FleetPairingStore::open(host.db.clone())
            .and_then(|s| s.label(token))
            .map_err(|_| StatusCode::UNAUTHORIZED)?
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let id = label
            .strip_prefix("peer:")
            .ok_or(StatusCode::UNAUTHORIZED)?;
        ensure_peer(&peers, id).map_err(|_| StatusCode::UNAUTHORIZED)?;
        id.into()
    };
    if envelope.version != VERSION {
        return Err(StatusCode::BAD_REQUEST);
    }
    host.call(&owner, envelope.request)
        .await
        .map(axum::Json)
        .map_err(|error| {
            if error.downcast_ref::<UndefinedContainer>().is_some() {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::CONFLICT
            }
        })
}
fn ensure_peer(peers: &FleetCoordinationStore, id: &str) -> Result<()> {
    ensure!(peers.peer(id)?.is_some_and(|p| p.enabled), "peer disabled");
    Ok(())
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use beale_contracts::compute::Container;

    fn container(engine: ContainerEngine) -> Resource {
        Resource::Container {
            definition: Container {
                id: uuid::Uuid::nil(),
                name: "example-container".into(),
                engine,
                host: LOCAL_HOST.into(),
                hosts: Vec::new(),
                image: "example:stable".into(),
                dockerfile: None,
                allow_auto_scaling: false,
                max_concurrent_agents: 1,
            },
        }
    }

    #[test]
    fn only_local_docker_uses_desktop_host_alias() {
        let docker = container(ContainerEngine::Docker);
        let endpoint = local_docker_endpoint(LOCAL_HOST, &docker, "127.0.0.1:43831");
        if cfg!(windows) {
            assert_eq!(
                endpoint.as_deref(),
                Some("ws://host.docker.internal:43831/v1/runners/connect")
            );
        } else {
            assert!(endpoint.is_none());
        }
        assert!(local_docker_endpoint("peer", &docker, "127.0.0.1:43831").is_none());
        assert!(
            local_docker_endpoint(
                LOCAL_HOST,
                &container(ContainerEngine::Podman),
                "127.0.0.1:43831"
            )
            .is_none()
        );
        assert!(local_docker_endpoint(LOCAL_HOST, &docker, "0.0.0.0:43831").is_none());
        assert!(local_docker_endpoint(LOCAL_HOST, &docker, "127.0.0.1:0").is_none());
    }
}
