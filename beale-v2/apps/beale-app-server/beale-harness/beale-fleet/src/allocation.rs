//! Owning-host admission, independent of models and Desktop lifetime.
use crate::docker::{ContainerStatus, DockerEnvironments};
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm_allocation::*;
use beale_storage::{HostDatabase, fleet_allocation::AllocationStore};
use std::{path::PathBuf, sync::Arc};

pub mod archives;
pub mod capacity;
pub mod http;
#[cfg(test)]
mod tests;

pub type CapacityFuture<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Capacity>> + Send + 'a>>;
pub trait CapacitySource: Send + Sync {
    fn measure<'a>(
        &'a self,
        environments: &'a DockerEnvironments,
        allocations: &'a [Allocation],
    ) -> CapacityFuture<'a>;
}

#[derive(Clone)]
pub struct Allocator {
    pub store: AllocationStore,
    pub environments: DockerEnvironments,
    pub source: Arc<dyn CapacitySource>,
    /// Last full measurement, reused briefly for feasibility queries.
    measured: Arc<std::sync::Mutex<Option<Capacity>>>,
    /// Host database used to authenticate paired-peer control tokens.
    db: HostDatabase,
}

/// A feasibility answer may reuse a measurement this recent. Admission and
/// enqueue always measure afresh.
const FEASIBILITY_MEASUREMENT_MS: i64 = 10_000;
impl Allocator {
    pub fn new(
        db: HostDatabase,
        environments: DockerEnvironments,
        source: Arc<dyn CapacitySource>,
    ) -> Result<Self> {
        Ok(Self {
            store: AllocationStore::open(db.clone())?,
            environments,
            source,
            measured: Arc::default(),
            db,
        })
    }
    pub async fn capacity(&self) -> Result<Capacity> {
        let capacity = self
            .source
            .measure(&self.environments, &self.store.allocations()?)
            .await?;
        if let Ok(mut measured) = self.measured.lock() {
            *measured = Some(capacity.clone());
        }
        Ok(capacity)
    }
    /// A measurement no older than ten seconds. A full measurement samples
    /// `docker stats` for about two seconds, longer than a leader should wait
    /// for every feasibility question.
    pub async fn recent_capacity(&self) -> Result<Capacity> {
        let now = Self::now();
        let cached = self.measured.lock().ok().and_then(|m| m.clone());
        if let Some(capacity) = cached
            && now >= capacity.observed_at_ms
            && now - capacity.observed_at_ms <= FEASIBILITY_MEASUREMENT_MS
        {
            return Ok(capacity);
        }
        self.capacity().await
    }
    pub fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0)
    }
    /// Admission and preparation are separate durable steps. Crash recovery
    /// inspects named resources; it never treats a deadline as proof of stop.
    pub async fn prepare_next(&self) -> Result<Option<Allocation>> {
        // Docker is optional. Do not probe its daemon on an idle host; an
        // unavailable daemon matters only when a container is queued.
        if !self.store.allocations()?.iter().any(|row| {
            row.phase == AllocationPhase::Queued
                && row.request.domain == self.environments.docker.engine().domain()
        }) {
            return Ok(None);
        }
        let capacity = self.capacity().await?;
        let Some(row) = self.store.admit_next(&capacity, Self::now())? else {
            return Ok(None);
        };
        if self.store.restore_bundle(&row.request.id)?.is_some() {
            return Ok(Some(row));
        }
        let id = row.request.id.clone();
        let result = async {
            if let Some(instance) = self
                .environments
                .store
                .instance_if_present(row.request.instance.parse()?)?
            {
                // Checked and recorded under the instance lock, as for a new
                // instance, so reconciliation cannot interleave.
                let _owner = self.lock_waiting(row.request.instance.parse()?).await?;
                ensure!(
                    instance.prepared
                        && instance.stopped
                        && instance.configuration.id == row.request.configuration
                        && instance.configuration.revision == row.request.configuration_revision,
                    "retained instance requires recovery"
                );
                let handle = instance.handle.context("retained container missing")?;
                ensure!(
                    self.environments.docker.inspect(&handle).await? == ContainerStatus::Stopped,
                    "retained execution is not stopped"
                );
                self.store.prepared(&id)
            } else {
                self.environments
                    .prepare_revision_if(
                        &row.request.configuration,
                        row.request.configuration_revision,
                        row.request.instance.parse()?,
                        || Ok(self.store.allocation(&id)?.phase == AllocationPhase::Reserved),
                        || self.store.prepared(&id),
                    )
                    .await
                    .map(|_| ())
            }
        }
        .await;
        if let Err(error) = result {
            // Report the preparation failure; reconciliation retries later.
            if let Err(reconcile) = self.reconcile(&row).await {
                beale_host_log::error!("Failed preparation awaits reconciliation: {reconcile:#}");
            }
            return Err(error);
        }
        Ok(Some(self.store.allocation(&row.request.id)?))
    }
    pub async fn reconcile(&self, row: &Allocation) -> Result<()> {
        self.reconcile_locked(row, false).await
    }
    /// Takes an instance lock that maintenance may hold briefly.
    async fn lock_waiting(&self, id: uuid::Uuid) -> Result<std::fs::File> {
        for _ in 0..100 {
            match self.environments.lock(id) {
                Err(error) if error.is::<crate::docker::InstanceBusy>() => {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                other => return other,
            }
        }
        self.environments.lock(id)
    }
    /// Reconciles `row` only if its reservation is still past its deadline
    /// when read under the instance lock: a preparation that finished before
    /// maintenance took the lock has refreshed the deadline.
    async fn reconcile_expired(&self, row: &Allocation) -> Result<()> {
        self.reconcile_locked(row, true).await
    }
    async fn reconcile_locked(&self, row: &Allocation, expired_only: bool) -> Result<()> {
        let _owner = self.environments.lock(row.request.instance.parse()?)?;
        // Preparation/launch may have advanced since maintenance took its
        // snapshot. Only the state read under the instance lock proves stop.
        let row = self.store.allocation(&row.request.id)?;
        if !matches!(
            row.phase,
            AllocationPhase::Reserved | AllocationPhase::Started
        ) || (expired_only && row.reservation_deadline_ms >= Self::now())
        {
            return Ok(());
        }
        match self
            .environments
            .store
            .instance_if_present(row.request.instance.parse()?)?
        {
            Some(mut instance) => {
                let handle = instance
                    .handle
                    .clone()
                    .context("partial allocation requires Docker preparation recovery")?;
                if self.environments.docker.stop(&handle).await? {
                    // A stop alone cannot release unpublished files or turn a
                    // failed checkpoint into deletion eligibility.
                    let never_started = row.execution.is_none() || instance.target != row.execution;
                    instance.stopped = true;
                    self.environments.store.save_instance(&instance)?;
                    self.store.confirm_stopped(&row.request.id, never_started)?;
                }
            }
            None => {
                // Only absence of creation intent after preparation maintenance
                // proves that no instance was started.
                self.store.confirm_stopped(&row.request.id, true)?;
            }
        }
        Ok(())
    }
    pub async fn checkpoint(
        &self,
        target: &beale_contracts::swarm_host::ExecutionTarget,
    ) -> Result<()> {
        let _owner = self.environments.lock(target.instance_id.parse()?)?;
        let instance = self.environments.store.validate_target(target)?;
        ensure!(
            instance.stopped && instance.target.as_ref() == Some(target),
            "checkpoint requires confirmed termination"
        );
        ensure!(
            self.environments
                .docker
                .inspect(
                    instance
                        .handle
                        .as_ref()
                        .context("retained instance missing")?
                )
                .await?
                == ContainerStatus::Stopped,
            "checkpoint execution still active"
        );
        // The original container and named volume are the durable same-host
        // checkpoint. Cross-host reconstruction additionally exports both.
        let rows = self.store.allocations()?;
        let row = rows
            .iter()
            .rev()
            .find(|r| {
                r.request.instance == target.instance_id
                    && r.execution.as_ref() == Some(target)
                    && r.request.agent == target.identity.agent_id
                    && r.request.scan == target.identity.scan_id
                    && r.request.leader == target.leader_id
                    && matches!(
                        r.phase,
                        AllocationPhase::Reserved
                            | AllocationPhase::Started
                            | AllocationPhase::Retained
                    )
            })
            .context("checkpoint allocation missing")?;
        self.store.confirm_stopped(&row.request.id, true)
    }
    pub fn start_maintenance(&self) -> tokio::task::JoinHandle<()> {
        let service = self.clone();
        // Image pulls can take minutes; prepare on bounded side tasks so
        // reconciliation, cleanup and other admissions keep running.
        let preparing = Arc::new(tokio::sync::Semaphore::new(2));
        tokio::spawn(async move {
            loop {
                let result = async {
                    for row in service.store.allocations()? {
                        if row.request.domain != service.environments.docker.engine().domain() {
                            continue;
                        }
                        if matches!(
                            row.phase,
                            AllocationPhase::Reserved | AllocationPhase::Started
                        ) && row.reservation_deadline_ms < Self::now()
                        {
                            let _ = service.reconcile_expired(&row).await;
                        }
                    }
                    service.cleanup().await?;
                    if let Ok(permit) = preparing.clone().try_acquire_owned() {
                        let worker = service.clone();
                        tokio::spawn(async move {
                            if let Err(error) = worker.prepare_next().await {
                                beale_host_log::error!("Hive preparation failed: {error:#}");
                            }
                            drop(permit);
                        });
                    }
                    anyhow::Ok(())
                }
                .await;
                if let Err(error) = result {
                    beale_host_log::error!("Hive allocation remains pending: {error:#}");
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        })
    }
    pub async fn cleanup(&self) -> Result<()> {
        let allocations = self.store.allocations()?;
        for mut environment in self.store.environments()? {
            if !allocations.iter().any(|a| {
                a.request.instance == environment.instance
                    && a.request.domain == self.environments.docker.engine().domain()
            }) {
                continue;
            }
            if environment.deletion == DeletionStep::Deleted {
                continue;
            }
            if environment.deletion == DeletionStep::Retained {
                match self.store.retention(
                    &environment.instance,
                    environment.generation,
                    RetentionAction::ClaimDelete { now: false },
                    Self::now(),
                ) {
                    Ok(claim) => environment = claim,
                    Err(_) => continue,
                }
            }
            let _owner = match self.environments.lock(environment.instance.parse()?) {
                Ok(owner) => owner,
                Err(_) => continue,
            };
            let result = async {
                let row = self
                    .environments
                    .store
                    .instance_if_present(environment.instance.parse()?)?;
                if let Some(row) = row {
                    let handle = row
                        .handle
                        .context("claimed deletion needs retained Docker identity")?;
                    if environment.deletion == DeletionStep::Claimed {
                        self.environments
                            .docker
                            .delete_container_step(&handle)
                            .await?;
                        self.store.deletion_step(
                            &environment.instance,
                            environment.generation,
                            DeletionStep::ContainerRemoved,
                        )?;
                        environment.deletion = DeletionStep::ContainerRemoved;
                    }
                    if environment.deletion == DeletionStep::ContainerRemoved {
                        self.environments.docker.delete_volume_step(&handle).await?;
                        self.store.deletion_step(
                            &environment.instance,
                            environment.generation,
                            DeletionStep::VolumeRemoved,
                        )?;
                    }
                } else {
                    // A reservation reconciled before creation has no physical
                    // resources, but advances through the same durable journal.
                    if environment.deletion == DeletionStep::Claimed {
                        self.store.deletion_step(
                            &environment.instance,
                            environment.generation,
                            DeletionStep::ContainerRemoved,
                        )?;
                        environment.deletion = DeletionStep::ContainerRemoved;
                    }
                    if environment.deletion == DeletionStep::ContainerRemoved {
                        self.store.deletion_step(
                            &environment.instance,
                            environment.generation,
                            DeletionStep::VolumeRemoved,
                        )?;
                    }
                }
                self.delete_archives(&environment.instance)?;
                self.store.deletion_step(
                    &environment.instance,
                    environment.generation,
                    DeletionStep::Deleted,
                )?;
                anyhow::Ok(())
            }
            .await;
            if let Err(error) = result {
                beale_host_log::error!(
                    "Claimed private environment cleanup remains pending: {error:#}"
                );
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct SystemCapacity {
    pub root: PathBuf,
}
impl CapacitySource for SystemCapacity {
    fn measure<'a>(
        &'a self,
        environments: &'a DockerEnvironments,
        allocations: &'a [Allocation],
    ) -> CapacityFuture<'a> {
        Box::pin(async move { capacity::measure(&self.root, environments, allocations).await })
    }
}
