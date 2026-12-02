//! Resource-owner reservations and launch receipts. Reservations have no timer:
//! only the canonical execution owner can release a reconciled worker.
use super::{allocation::Hosts, launch::NativeLauncher};
use anyhow::{Context, Result, ensure};
use beale_contracts::{
    compute::Inventory,
    runner::{Bootstrap, Purpose},
    swarm_compute::*,
};
use beale_fleet::{FleetCoordinationStore, FleetStore};
use beale_storage::{
    HostDatabase,
    rusqlite::{OptionalExtension, params},
};
use futures_util::future::BoxFuture;
use std::{path::PathBuf, sync::Arc};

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

    fn prepare<'a>(&'a self, id: &'a str, resource: &'a Resource) -> BoxFuture<'a, Result<()>>;
    fn launch<'a>(
        &'a self,
        id: &'a str,
        resource: &'a Resource,
        bootstrap: Bootstrap,
    ) -> BoxFuture<'a, Result<()>>;
}
#[derive(Clone)]
pub struct Host {
    pub db: HostDatabase,
    pub root: PathBuf,
    pub launcher: Arc<dyn Launcher>,
    pub effects: Arc<tokio::sync::Mutex<()>>,
    pub memory_poll: Arc<tokio::sync::Mutex<()>>,
}
impl Host {
    pub fn native(db: HostDatabase, root: PathBuf) -> Result<Self> {
        super::memory::migrate(&db)?;
        Ok(Self {
            launcher: Arc::new(NativeLauncher::new(root.clone())),
            db,
            root,
            effects: Arc::new(tokio::sync::Mutex::new(())),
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
        ensure!(
            beale_contracts::swarm::identifier(owner),
            "invalid compute owner"
        );
        match request {
            Request::Snapshot => Ok(Response::Snapshot(self.snapshot(owner).await?)),
            Request::Reserve { reservation } => {
                ensure!(
                    beale_contracts::swarm::identifier(&reservation.assignment_id)
                        && beale_contracts::swarm::identifier(&reservation.workspace_id),
                    "invalid reservation identity"
                );
                // Replay does not depend on current inventory or lowered limits.
                if let Some(response) = self.replay(owner, &reservation)? {
                    return Ok(response);
                }
                let (limit, scale) = match &reservation.resource {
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
                        Inventory {
                            clusters: vec![],
                            containers: vec![definition.clone()],
                        }
                        .validate()?;
                        (
                            definition.max_concurrent_agents,
                            definition.allow_auto_scaling,
                        )
                    }
                };
                let budget = self.memory_budget(&reservation.resource).await?;
                self.reserve_budget(owner, &reservation, limit, scale, budget)
            }
            Request::Prepare { runtime_id } => {
                let _guard = self.effects.lock().await;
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
                let _guard = self.effects.lock().await;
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
                    self.launcher
                        .launch(&runtime_id, &resource, bootstrap)
                        .await?;
                }
                Ok(Response::Launched)
            }
            Request::Dispatched { assignment_id } => {
                self.db.with_connection(|db|{db.execute("UPDATE swarm_compute_slots SET dispatched_at=coalesce(dispatched_at,?3) WHERE owner=?1 AND assignment_id=?2",params![owner,assignment_id,i64::try_from(crate::runner::now())?])?;Ok(())})?;
                Ok(Response::Recorded)
            }
            Request::Release { assignment_id } => {
                ensure!(
                    beale_contracts::swarm::identifier(&assignment_id),
                    "invalid assignment identity"
                );
                self.db.with_connection(|db| {
                    // Tombstone also fences a delayed first reservation request.
                    db.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,released) VALUES(?1,?2,'','',1) ON CONFLICT(owner,assignment_id) DO UPDATE SET released=1",params![owner,assignment_id])?;Ok(())
                })?;
                Ok(Response::Released)
            }
        }
    }
    fn instance(&self, owner: &str, id: &str) -> Result<(Resource, bool, bool)> {
        self.db.with_connection(|db| {
            let (resource,prepared,attempted):(String,bool,bool)=db.query_row("SELECT resource,prepared,attempted FROM swarm_compute_instances WHERE id=?1 AND owner=?2",params![id,owner],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            Ok((serde_json::from_str(&resource)?,prepared,attempted))
        })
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
            if let Some(response)=replay(&tx,owner,request)? {return Ok(response);}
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
            if runtime.is_none() && !scale && matches!(request.resource,Resource::Container {..}) && instances.iter().any(|(_,_,_,encoded)|serde_json::from_str::<Resource>(encoded).is_ok_and(|old|!reusable(&old,&request.resource))) {
                anyhow::bail!("container configuration changed; reconcile its existing runtime before reuse");
            }
            let runtime=if let Some(id)=runtime {id} else {
                let id=uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO swarm_compute_instances(id,owner,resource_key,resource) VALUES(?1,?2,?3,?4)",params![id,owner,key,serde_json::to_string(&request.resource)?])?;
                id
            };
            tx.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,memory_bytes) VALUES(?1,?2,?3,?4,?5)",params![owner,request.assignment_id,runtime,serde_json::to_string(request)?,i64::try_from(budget.worker)?])?;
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
        ensure!(
            serde_json::from_str::<Reservation>(&old)? == *request,
            "reservation identity conflict"
        );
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
                .timeout(std::time::Duration::from_secs(120))
                .build()?,
        })
    }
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
            let seconds = if matches!(request, Request::Prepare { .. } | Request::Launch { .. }) {
                120
            } else {
                5
            };
            let mut response = self
                .client
                .post(format!("{}{}", peer.endpoint.trim_end_matches('/'), PATH))
                .bearer_auth(&peer.control_token)
                .timeout(std::time::Duration::from_secs(seconds))
                .json(&Envelope {
                    version: VERSION,
                    request,
                })
                .send()
                .await?
                .error_for_status()?;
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
    fn endpoint(&self, _host: &str, _resource: &Resource) -> Result<String> {
        ensure!(
            !self.endpoint.is_empty(),
            "set BEALE_GUEST_PROXY_URL to the guest-reachable runner WebSocket URL"
        );
        let url = reqwest::Url::parse(&self.endpoint).context("invalid guest proxy URL")?;
        ensure!(
            matches!(url.scheme(), "ws" | "wss")
                && url.host_str().is_some()
                && url.path() == beale_contracts::runner::CONNECT_PATH
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none(),
            "guest proxy URL must address the runner WebSocket route"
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
        .map_err(|_| StatusCode::CONFLICT)
}
fn ensure_peer(peers: &FleetCoordinationStore, id: &str) -> Result<()> {
    ensure!(peers.peer(id)?.is_some_and(|p| p.enabled), "peer disabled");
    Ok(())
}
