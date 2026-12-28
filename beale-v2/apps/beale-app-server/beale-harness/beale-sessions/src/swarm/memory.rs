//! RAM admission is a forecast, not an OS memory limit. Pending reservations
//! remain charged until a settled worker is represented by a successful sample.
use super::host::Host;
use anyhow::Result;
use beale_contracts::swarm_compute::Resource;
use beale_storage::{
    HostDatabase,
    rusqlite::{Connection, params},
};
use std::collections::BTreeMap;

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const POLL_MS: u64 = 5_000;
pub const SETTLE_MS: u64 = 30_000;
const HISTORY_MS: u64 = 300_000;
const MIB: u64 = 1024 * 1024;
const CONTAINER_COLD_BYTES: u64 = 512 * MIB;
const CONTAINER_MIN_BYTES: u64 = 256 * MIB;
const VM_MIN_BYTES: u64 = GIB;
const HOST_MIN_HEADROOM_BYTES: u64 = 512 * MIB;
pub const MIGRATION:&str="
ALTER TABLE swarm_compute_slots ADD COLUMN memory_bytes INTEGER NOT NULL DEFAULT 1073741824;
ALTER TABLE swarm_compute_slots ADD COLUMN dispatched_at INTEGER;
ALTER TABLE swarm_compute_slots ADD COLUMN memory_accounted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE swarm_compute_placements ADD COLUMN dispatch_ack INTEGER NOT NULL DEFAULT 0;
CREATE TABLE swarm_compute_memory_poll(singleton INTEGER PRIMARY KEY CHECK(singleton=1),at_ms INTEGER NOT NULL);
INSERT INTO swarm_compute_memory_poll VALUES(1,0);
CREATE TABLE swarm_compute_memory_samples(id INTEGER PRIMARY KEY,at_ms INTEGER NOT NULL,bytes INTEGER NOT NULL,workers INTEGER NOT NULL);
";
pub const ESTIMATES_MIGRATION: &str = "
ALTER TABLE swarm_compute_memory_samples ADD COLUMN kind TEXT NOT NULL DEFAULT 'legacy';
ALTER TABLE swarm_compute_memory_samples ADD COLUMN resource_key TEXT NOT NULL DEFAULT '';
CREATE INDEX swarm_compute_memory_samples_resource_time ON swarm_compute_memory_samples(kind,resource_key,at_ms);
";
#[derive(Clone, Copy, Default, serde::Deserialize)]
pub struct Usage {
    pub resident_bytes: u64,
    pub startup_bytes: u64,
}
#[derive(Clone, Copy)]
pub struct Budget {
    pub available: u64,
    pub headroom: u64,
    pub worker: u64,
}
impl Budget {
    pub fn fits(&self, pending: u64) -> bool {
        self.available
            .saturating_sub(self.headroom)
            .saturating_sub(pending)
            >= self.worker
    }
}
pub fn pending(db: &Connection) -> Result<u64> {
    Ok(u64::try_from(db.query_row("SELECT coalesce(sum(memory_bytes),0) FROM swarm_compute_slots WHERE released=0 AND memory_accounted=0",[],|r|r.get::<_,i64>(0))?)?)
}
fn estimate(db: &Connection, now: u64, resource: &Resource) -> Result<u64> {
    let (kind, cold, minimum) = match resource {
        Resource::Container { .. } => ("container", CONTAINER_COLD_BYTES, CONTAINER_MIN_BYTES),
        Resource::Vm { .. } => ("vm", GIB + GIB / 4, VM_MIN_BYTES),
    };
    let (bytes,workers):(i64,i64)=db.query_row("SELECT coalesce(sum(bytes),0),coalesce(sum(workers),0) FROM swarm_compute_memory_samples WHERE kind=?1 AND resource_key=?2 AND at_ms>=?3 AND at_ms<=?4",params![kind,resource.key(),i64::try_from(now.saturating_sub(HISTORY_MS))?,i64::try_from(now)?],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let bytes = u64::try_from(bytes)?;
    let workers = u64::try_from(workers)?;
    if workers == 0 {
        return Ok(cold);
    }
    let mean = bytes.div_ceil(workers).max(minimum);
    Ok(mean.saturating_add(mean.div_ceil(4)))
}
fn kind(resource: &Resource) -> &'static str {
    match resource {
        Resource::Container { .. } => "container",
        Resource::Vm { .. } => "vm",
    }
}
/// Multiple origin runners in one VM/non-scaling container are one physical
/// memory sample. Scaling container runtimes each represent their own instance.
fn physical(id: &str, resource: &Resource) -> String {
    match resource {
        Resource::Container { definition } if definition.allow_auto_scaling => {
            format!("instance:{id}")
        }
        _ => resource.key(),
    }
}
struct Group {
    id: String,
    resource: Resource,
    slots: Vec<(String, String)>,
}
impl Host {
    pub async fn poll_memory(&self) -> Result<()> {
        self.poll_memory_at(crate::runner::now()).await
    }
    pub(super) async fn poll_memory_at(&self, now: u64) -> Result<()> {
        let Ok(_guard) = self.memory_poll.try_lock() else {
            return Ok(());
        };
        let claimed=self.db.with_connection(|db| {
            Ok(db.execute("UPDATE swarm_compute_memory_poll SET at_ms=?1 WHERE singleton=1 AND (at_ms=0 OR at_ms>?1 OR at_ms<=?2)",params![i64::try_from(now)?,i64::try_from(now.saturating_sub(POLL_MS))?])?==1)
        })?;
        if !claimed {
            return Ok(());
        }
        let groups=self.db.with_connection(|db| {
            let mut query=db.prepare("SELECT i.id,i.resource,s.owner,s.assignment_id FROM swarm_compute_slots s JOIN swarm_compute_instances i ON i.id=s.runtime_id WHERE s.released=0 AND s.dispatched_at IS NOT NULL AND s.dispatched_at<=?1")?;
            let rows=query.query_map([i64::try_from(now.saturating_sub(SETTLE_MS))?],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?.collect::<Result<Vec<_>,_>>()?;
            let mut groups:BTreeMap<String,Group>=BTreeMap::new();
            for (id,document,owner,assignment) in rows {
                let resource:Resource=serde_json::from_str(&document)?;
                groups.entry(physical(&id,&resource)).or_insert_with(||Group{id,resource,slots:vec![]}).slots.push((owner,assignment));
            }
            Ok(groups)
        })?;
        let mut samples_by_resource = BTreeMap::<String, (&'static str, u64, u64)>::new();
        let mut accounted = Vec::new();
        use futures_util::StreamExt;
        let samples = futures_util::stream::iter(groups.into_values())
            .map(|group| async move {
                let sample = self.launcher.memory(&group.id, &group.resource).await;
                (group, sample)
            })
            .buffer_unordered(8)
            .collect::<Vec<_>>()
            .await;
        for (group, sample) in samples {
            if let Ok(Some(usage)) = sample
                && usage.resident_bytes > 0
            {
                let sample = samples_by_resource.entry(group.resource.key()).or_insert((
                    kind(&group.resource),
                    0,
                    0,
                ));
                sample.1 = sample.1.saturating_add(usage.resident_bytes);
                sample.2 = sample.2.saturating_add(group.slots.len() as u64);
                accounted.extend(group.slots);
            }
        }
        self.db.with_connection(|db| {
            let tx=db.transaction()?;
            for (resource_key, (kind, bytes, workers)) in samples_by_resource {
                tx.execute("INSERT INTO swarm_compute_memory_samples(at_ms,bytes,workers,kind,resource_key) VALUES(?1,?2,?3,?4,?5)",params![i64::try_from(now)?,i64::try_from(bytes)?,i64::try_from(workers)?,kind,resource_key])?;
            }
            tx.execute("DELETE FROM swarm_compute_memory_samples WHERE id NOT IN (SELECT id FROM swarm_compute_memory_samples ORDER BY id DESC LIMIT 120)",[])?;
            for (owner,assignment) in accounted {tx.execute("UPDATE swarm_compute_slots SET memory_accounted=1 WHERE owner=?1 AND assignment_id=?2 AND released=0",params![owner,assignment])?;}
            tx.commit()?;Ok(())
        })
    }
    pub(super) async fn memory_budget(&self, resource: &Resource) -> Result<Budget> {
        self.poll_memory().await?;
        let mut worker = self
            .db
            .with_connection(|db| estimate(db, crate::runner::now(), resource))?;
        // For an unstarted VM, its configured startup allocation can exceed the
        // learned incremental worker size; account for that before booting it.
        if matches!(resource, Resource::Vm { .. })
            && let Ok(Some(usage)) = self.launcher.memory("", resource).await
        {
            worker = worker.max(usage.startup_bytes);
        }
        let (total, available) = self.launcher.host_memory(&self.root);
        Ok(Budget {
            available: available.min(total),
            headroom: (total / 50).max(HOST_MIN_HEADROOM_BYTES),
            worker,
        })
    }
}
pub fn migrate(db: &HostDatabase) -> Result<()> {
    db.migrate_schema(
        "swarm-compute",
        &[
            super::allocation::MIGRATION,
            MIGRATION,
            "CREATE TABLE swarm_task_compute_receipts(workspace_id TEXT NOT NULL, operation_id TEXT NOT NULL, document TEXT NOT NULL, PRIMARY KEY(workspace_id,operation_id)); CREATE TABLE swarm_compute_reservation_ids(assignment_id TEXT PRIMARY KEY, reservation_id TEXT NOT NULL); CREATE TABLE swarm_compute_replacements(assignment_id TEXT PRIMARY KEY, reservation_id TEXT NOT NULL);",
            "CREATE TABLE swarm_task_cancel_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id)); CREATE TABLE swarm_compute_cancellations(assignment_id TEXT PRIMARY KEY);",
            "CREATE TABLE swarm_task_abandon_receipts(workspace_id TEXT NOT NULL,operation_id TEXT NOT NULL,document TEXT NOT NULL,PRIMARY KEY(workspace_id,operation_id));",
            super::host::LIFECYCLE_MIGRATION,
            ESTIMATES_MIGRATION,
            super::host::SHOUT_MIGRATION,
            super::host::SHOUT_PRIORITY_MIGRATION,
        ],
    )
}

#[cfg(test)]
mod tests;
