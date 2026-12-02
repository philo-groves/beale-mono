use super::*;
use beale_contracts::{
    compute::*,
    swarm_compute::{Machine, Request, Reservation, Resource, Response, Snapshot},
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn snapshot(ram: u64, disk: u64) -> Snapshot {
    Snapshot {
        warm_resources: vec![],
        memory_available: ram,
        disk_available: disk,
        machines: vec![Machine {
            id: "vm-example".into(),
            max_concurrent_agents: 1,
            discovery: true,
            validation: true,
            all_workspaces: true,
            workspace_ids: vec![],
        }],
    }
}

#[test]
fn warm_vms_are_reused_before_cold_vms_but_still_precede_containers() {
    let inventory = Inventory {
        clusters: vec![],
        containers: vec![test_container()],
    };
    let mut state = snapshot(1, 1);
    let mut cold = state.machines[0].clone();
    cold.id = "a-cold-vm".into();
    state.machines.push(cold);
    state.warm_resources = vec![
        "vm:vm-example".into(),
        format!("container:{}", test_container().id),
    ];
    let ranked = allocation::candidates(
        &inventory,
        &Selection::default(),
        "workspace-example",
        Purpose::Discovery,
        vec![("local".into(), state)],
    )
    .unwrap();
    assert_eq!(
        ranked[0].resource,
        Resource::Vm {
            id: "vm-example".into()
        }
    );
    assert_eq!(
        ranked[1].resource,
        Resource::Vm {
            id: "a-cold-vm".into()
        }
    );
    assert!(matches!(ranked[2].resource, Resource::Container { .. }));
}

struct LostReserve {
    inner: Arc<dyn allocation::Hosts>,
    lost: std::sync::atomic::AtomicBool,
}

#[tokio::test]
async fn task_reservation_response_loss_preserves_attempt_and_reuses_slot() {
    use beale_contracts::swarm::tasks::{AttemptStatus, Priority};
    let mut f = Fixture::with_limit(2).await;
    f.service.allocator.hosts = Arc::new(LostReserve {
        inner: f.service.allocator.hosts.clone(),
        lost: std::sync::atomic::AtomicBool::new(false),
    });
    let task = super::tasks::create(&f, "lost-reserve", Priority::Normal, vec![]);
    let admitted = super::tasks::enqueue(&f, &task, "lost-reserve");
    assert!(f.service.tick().await.is_err());
    let restarted = Service::new(
        HostDatabase::open(&f.path).unwrap(),
        Journal::open(HostDatabase::open(&f.path).unwrap()).unwrap(),
        Registry::default(),
        f.service.allocator.hosts.clone(),
    )
    .unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(
        f.assignment(&admitted.agent.assignment_id).runner_id,
        f.root.runner_id
    );
    let tasks = beale_swarm::tasks::TaskStore::open(f.service.db.clone()).unwrap();
    let attempts = tasks.attempts(&task.workspace_id, &task.id).unwrap();
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].id, admitted.attempt.id);
    assert_eq!(attempts[0].status, AttemptStatus::Running);
    let slots: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(slots, 2);
}
impl allocation::Hosts for LostReserve {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            let reserve = matches!(request, Request::Reserve { .. });
            let response = self.inner.call(host, request).await?;
            if reserve && !self.lost.swap(true, Ordering::SeqCst) {
                anyhow::bail!("synthetic lost reservation response");
            }
            Ok(response)
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}
#[tokio::test]
async fn lost_reservation_reply_replays_persisted_placement_after_scheduler_restart() {
    let mut f = Fixture::with_limit(2).await;
    f.service.allocator.hosts = Arc::new(LostReserve {
        inner: f.service.allocator.hosts.clone(),
        lost: std::sync::atomic::AtomicBool::new(false),
    });
    let child = f.child(&f.root, "lost-reserve-example");
    assert!(f.service.tick().await.is_err());
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let restarted = Service::new(
        f.service.db.clone(),
        f.service.journal.clone(),
        Registry::default(),
        f.service.allocator.hosts.clone(),
    )
    .unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(
        f.assignment(&child.assignment_id).runner_id,
        f.root.runner_id
    );
    let count: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(count, 2);
}

struct PausedPrepare {
    inner: Arc<dyn allocation::Hosts>,
    entered: tokio::sync::Notify,
    resume: tokio::sync::Notify,
    paused: std::sync::atomic::AtomicBool,
}
impl allocation::Hosts for PausedPrepare {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Prepare { .. })
                && !self.paused.swap(true, Ordering::SeqCst)
            {
                self.entered.notify_one();
                self.resume.notified().await;
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}
#[tokio::test]
async fn cancellation_while_guest_startup_is_pending_never_dispatches_the_child() {
    let mut f = Fixture::with_limit(2).await;
    let hosts = Arc::new(PausedPrepare {
        inner: f.service.allocator.hosts.clone(),
        entered: tokio::sync::Notify::new(),
        resume: tokio::sync::Notify::new(),
        paused: std::sync::atomic::AtomicBool::new(false),
    });
    f.service.allocator.hosts = hosts.clone();
    let child = f.child(&f.root, "cancel-startup-example");
    let service = f.service.clone();
    let tick = tokio::spawn(async move { service.tick().await });
    tokio::time::timeout(std::time::Duration::from_secs(5), hosts.entered.notified())
        .await
        .unwrap();
    f.service.cancel("assignment-example").unwrap();
    hosts.resume.notify_one();
    tick.await.unwrap().unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let occupied: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(occupied, 1);
}
fn cluster(members: Vec<MemberId>) -> Cluster {
    Cluster {
        id: uuid::Uuid::from_u128(2),
        name: "Example cluster".into(),
        used_for: ClusterUsage::default(),
        workspace_scope: WorkspaceScope::default(),
        members: members
            .into_iter()
            .map(|id| Member {
                id,
                label: "Example member".into(),
            })
            .collect(),
    }
}

#[test]
fn placement_orders_ram_then_disk_and_vms_before_containers_within_each_server() {
    let cluster = cluster(vec![
        MemberId::Server {
            id: "server-a".into(),
        },
        MemberId::Server {
            id: "server-b".into(),
        },
    ]);
    let inventory = Inventory {
        clusters: vec![cluster.clone()],
        containers: vec![
            Container {
                host: "server-a".into(),
                ..test_container()
            },
            Container {
                id: uuid::Uuid::from_u128(3),
                host: "server-b".into(),
                ..test_container()
            },
        ],
    };
    let selection = Selection {
        discovery: Some(cluster.id),
        validation: None,
    };
    let candidates = allocation::candidates(
        &inventory,
        &selection,
        "workspace-example",
        Purpose::Discovery,
        vec![
            ("outside".into(), snapshot(999, 999)),
            ("server-a".into(), snapshot(10, 100)),
            ("server-b".into(), snapshot(11, 1)),
        ],
    )
    .unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|c| c.host.as_str())
            .collect::<Vec<_>>(),
        ["server-b", "server-b", "server-a", "server-a"]
    );
    assert!(matches!(candidates[0].resource, Resource::Vm { .. }));
    assert!(matches!(candidates[1].resource, Resource::Container { .. }));
    let tied = allocation::candidates(
        &inventory,
        &selection,
        "workspace-example",
        Purpose::Discovery,
        vec![
            ("server-b".into(), snapshot(10, 1)),
            ("server-a".into(), snapshot(10, 100)),
        ],
    )
    .unwrap();
    assert_eq!(tied[0].host, "server-a");
}
#[test]
fn explicit_membership_workspace_and_purpose_are_required_and_local_is_local() {
    let mut c = cluster(vec![MemberId::Container {
        id: test_container().id,
    }]);
    c.used_for.discovery = false;
    c.workspace_scope = WorkspaceScope {
        all_workspaces: false,
        workspace_ids: vec!["workspace-example".into()],
    };
    let inventory = Inventory {
        clusters: vec![c.clone()],
        containers: vec![test_container()],
    };
    let selection = Selection {
        discovery: Some(c.id),
        validation: Some(c.id),
    };
    assert!(
        allocation::eligible_hosts(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Discovery
        )
        .is_err()
    );
    assert!(
        allocation::eligible_hosts(
            &inventory,
            &selection,
            "other-workspace",
            Purpose::Validation
        )
        .is_err()
    );
    let selected = allocation::candidates(
        &inventory,
        &selection,
        "workspace-example",
        Purpose::Validation,
        vec![("local".into(), snapshot(1, 1))],
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert!(matches!(selected[0].resource, Resource::Container { .. }));
    let local = allocation::candidates(
        &inventory,
        &Selection::default(),
        "other-workspace",
        Purpose::Discovery,
        vec![
            ("local".into(), snapshot(1, 1)),
            ("remote".into(), snapshot(999, 999)),
        ],
    )
    .unwrap();
    assert_eq!(local.len(), 2);
    assert!(local.iter().all(|c| c.host == "local"));
}

#[tokio::test]
async fn threshold_queues_then_reuses_same_guest_after_completion() {
    let f = Fixture::with_limit(2).await;
    let a = f.child(&f.root, "child-a");
    let b = f.child(&f.root, "child-b");
    f.service.tick().await.unwrap();
    let run = f.service.get("assignment-example").unwrap();
    let running = run
        .agents
        .iter()
        .find(|a| a.parent_id.is_some() && a.status == AgentStatus::Running)
        .unwrap();
    let queued = run
        .agents
        .iter()
        .find(|a| a.parent_id.is_some() && a.status == AgentStatus::Queued)
        .unwrap();
    assert_eq!(
        f.assignment(&running.assignment_id).runner_id,
        f.root.runner_id
    );
    f.complete(&running.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.assignment(&queued.assignment_id).runner_id,
        f.root.runner_id
    );
    let instances: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM swarm_compute_instances", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(instances, 1);
    assert_ne!(a.id, b.id);
}

#[tokio::test]
async fn dispatch_retargets_parent_shell_to_the_allocated_guest_os() {
    let f = Fixture::new().await;
    let mut template: Template =
        serde_json::from_value(f.service.store.host_config("assignment-example").unwrap()).unwrap();
    template
        .root
        .required_capabilities
        .push(TOOLS_CAPABILITY.into());
    template.root.tools.push(ToolBinding {name:"powershell".into(),owner:ToolOwner::Base,location:ToolLocation::Guest,review:Review::Required,definition:json!({"type":"function","name":"powershell","parameters":{"type":"object","properties":{}}})});
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE swarm_runs SET host_config=?1 WHERE id='assignment-example'",
                [serde_json::to_string(&template)?],
            )?;
            Ok(())
        })
        .unwrap();
    let child = f.child(&f.root, "cross-os-example");
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.assignment_id);
    assert!(
        assignment
            .tools
            .iter()
            .any(|t| t.name == "bash" && t.definition["name"] == "bash")
    );
    assert!(!assignment.tools.iter().any(|t| t.name == "powershell"));
}

#[tokio::test]
async fn expired_assignment_retains_capacity_and_cancelled_queue_never_dispatches() {
    let f = Fixture::with_limit(1).await;
    let child = f.child(&f.root, "child-example");
    let mut root = f.root.clone();
    root.lease_expires_at_ms = 1;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?1 WHERE id='assignment-example'",
                [serde_json::to_string(&root)?],
            )?;
            Ok(())
        })
        .unwrap();
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&root.agent_id)
            .unwrap()
            .status,
        AgentStatus::Uncertain
    );
    f.service.cancel("assignment-example").unwrap();
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Cancelled
    );
    let slots: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM swarm_compute_slots WHERE released=0",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(slots, 1);
}

#[tokio::test]
async fn child_purpose_selects_its_session_cluster_and_is_not_inherited_from_parent() {
    let f = Fixture::new().await;
    let mut validation = test_container();
    validation.id = uuid::Uuid::from_u128(5);
    validation.name = "Example validation container".into();
    let c = cluster(vec![MemberId::Container { id: validation.id }]);
    for edit in [
        Edit::SaveContainer(validation),
        Edit::SaveCluster(c.clone()),
    ] {
        f.service
            .db
            .edit_compute_inventory(Mutation {
                expected_revision: f.service.db.compute_inventory().unwrap().revision,
                edit,
            })
            .unwrap();
    }
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "INSERT INTO session_compute VALUES('session-example',?1)",
                [serde_json::to_string(&Selection {
                    discovery: None,
                    validation: Some(c.id),
                })?],
            )?;
            Ok(())
        })
        .unwrap();
    let child: Agent = serde_json::from_value(
        f.service
            .tool(
                &f.root,
                "validation-example",
                beale_swarm::DELEGATE,
                json!({"role":"verifier","task":"Example verification","purpose":"validation"}),
            )
            .unwrap(),
    )
    .unwrap();
    f.service.tick().await.unwrap();
    let assigned = f.assignment(&child.assignment_id);
    assert_eq!(assigned.purpose, Purpose::Validation);
    assert_ne!(assigned.runner_id, f.root.runner_id);
    assert!(
        f.service
            .tool(
                &f.root,
                "missing-purpose",
                beale_swarm::DELEGATE,
                json!({"role":"worker","task":"Example task"})
            )
            .is_err()
    );
}

struct CountingLauncher {
    launches: AtomicUsize,
    fail: bool,
}

struct MemoryHosts {
    inner: Arc<dyn allocation::Hosts>,
    all_full: std::sync::atomic::AtomicBool,
    tried: Mutex<Vec<String>>,
}
impl allocation::Hosts for MemoryHosts {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Snapshot) {
                return Ok(Response::Snapshot(Snapshot {
                    memory_available: if host == "server-a" {
                        20 * memory::GIB
                    } else {
                        10 * memory::GIB
                    },
                    disk_available: 100 * memory::GIB,
                    machines: vec![],
                    warm_resources: vec![],
                }));
            }
            if matches!(request, Request::Reserve { .. }) {
                self.tried.lock().unwrap().push(host.into());
                if host == "server-a" || self.all_full.load(Ordering::SeqCst) {
                    return Ok(Response::MemoryPressure);
                }
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}
#[tokio::test]
async fn ram_pressure_tries_another_server_and_keeps_work_queued_until_one_fits() {
    let mut f = Fixture::with_limit(10).await;
    let a = Container {
        id: uuid::Uuid::from_u128(80),
        name: "Example A".into(),
        host: "server-a".into(),
        ..test_container()
    };
    let b = Container {
        id: uuid::Uuid::from_u128(81),
        name: "Example B".into(),
        host: "server-b".into(),
        ..test_container()
    };
    let selected = cluster(vec![
        MemberId::Server {
            id: "server-a".into(),
        },
        MemberId::Server {
            id: "server-b".into(),
        },
    ]);
    for edit in [
        Edit::SaveContainer(a),
        Edit::SaveContainer(b),
        Edit::SaveCluster(selected.clone()),
    ] {
        f.service
            .db
            .edit_compute_inventory(Mutation {
                expected_revision: f.service.db.compute_inventory().unwrap().revision,
                edit,
            })
            .unwrap();
    }
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "INSERT INTO session_compute VALUES('session-example',?1)",
                [serde_json::to_string(&Selection {
                    discovery: Some(selected.id),
                    validation: None,
                })?],
            )?;
            Ok(())
        })
        .unwrap();
    let hosts = Arc::new(MemoryHosts {
        inner: f.service.allocator.hosts.clone(),
        all_full: std::sync::atomic::AtomicBool::new(true),
        tried: Mutex::new(vec![]),
    });
    f.service.allocator.hosts = hosts.clone();
    let tasks = beale_swarm::tasks::TaskStore::open(f.service.db.clone()).unwrap();
    let task = super::tasks::create(
        &f,
        "memory-placement-example",
        beale_contracts::swarm::tasks::Priority::Normal,
        vec![],
    );
    let mut spec = task.spec.clone();
    spec.purpose = Purpose::Discovery;
    let task = tasks
        .edit(&task.workspace_id, &task.id, task.revision, spec)
        .unwrap();
    let child = super::tasks::enqueue(&f, &task, "memory-placement-example").agent;
    f.service.tick().await.unwrap();
    assert_eq!(
        tasks.get(&task.workspace_id, &task.id).unwrap().status,
        beale_contracts::swarm::tasks::TaskStatus::Queued
    );
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Queued
    );
    assert!(!f.service.allocator.reserved(&child.assignment_id).unwrap());
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    assert_eq!(*hosts.tried.lock().unwrap(), ["server-a", "server-b"]);
    hosts.all_full.store(false, Ordering::SeqCst);
    f.service.tick().await.unwrap();
    assert_eq!(
        tasks.get(&task.workspace_id, &task.id).unwrap().status,
        beale_contracts::swarm::tasks::TaskStatus::Running
    );
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Running
    );
    let candidate: String = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1",
                [&child.assignment_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<allocation::Candidate>(&candidate)
            .unwrap()
            .host,
        "server-b"
    );
    assert_eq!(
        *hosts.tried.lock().unwrap(),
        ["server-a", "server-b", "server-a", "server-b"]
    );
}

#[tokio::test]
async fn peer_route_derives_owner_and_rejects_client_tokens_and_wrong_versions() {
    use beale_storage::{
        fleet_coordination::{FleetCoordinationStore, FleetPeer},
        fleet_pairing::FleetPairingStore,
    };
    use tower::ServiceExt;
    let f = Fixture::new().await;
    let peers = FleetCoordinationStore::open(f.service.db.clone()).unwrap();
    let peer_id = uuid::Uuid::from_u128(7).to_string();
    peers
        .save_peer(&FleetPeer {
            id: peer_id.clone(),
            endpoint: "https://compute.example.ts.net/".into(),
            control_token: "d".repeat(64),
            enabled: true,
            protocol_major: beale_contracts::PROTOCOL_MAJOR,
        })
        .unwrap();
    let pairing = FleetPairingStore::open(f.service.db.clone()).unwrap();
    let peer_token = "b".repeat(64);
    let client_token = "c".repeat(64);
    pairing
        .issue(&peer_token, &format!("peer:{peer_id}"), false, 1)
        .unwrap();
    pairing
        .issue(&client_token, "paired-client", false, 1)
        .unwrap();
    let app = host::router(
        host_fixture(
            &f,
            Arc::new(CountingLauncher {
                launches: AtomicUsize::new(0),
                fail: false,
            }),
        ),
        "a".repeat(64),
    );
    for (token, version, status) in [
        (&client_token, 2, 401),
        (&peer_token, 1, 400),
        (&peer_token, 2, 200),
    ] {
        let response = app
            .clone()
            .oneshot(
                axum::http::Request::post(beale_contracts::swarm_compute::PATH)
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        serde_json::to_vec(&beale_contracts::swarm_compute::Envelope {
                            version,
                            request: Request::Release {
                                assignment_id: "route-example".into(),
                            },
                        })
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), status);
    }
    let owner: String = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT owner FROM swarm_compute_slots WHERE assignment_id='route-example'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(owner, peer_id);
}
impl host::Launcher for CountingLauncher {
    fn prepare<'a>(
        &'a self,
        _id: &'a str,
        _resource: &'a Resource,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn launch<'a>(
        &'a self,
        _id: &'a str,
        _resource: &'a Resource,
        _bootstrap: Bootstrap,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.launches.fetch_add(1, Ordering::SeqCst);
            ensure!(!self.fail, "synthetic lost launch response");
            Ok(())
        })
    }
}
fn host_fixture(f: &Fixture, launcher: Arc<dyn host::Launcher>) -> host::Host {
    host::Host {
        db: f.service.db.clone(),
        root: f.path.clone(),
        launcher,
        effects: Arc::new(tokio::sync::Mutex::new(())),
        memory_poll: Arc::new(tokio::sync::Mutex::new(())),
    }
}
fn reservation(id: &str, resource: Resource) -> Reservation {
    Reservation {
        assignment_id: id.into(),
        workspace_id: "workspace-example".into(),
        purpose: Purpose::Validation,
        resource,
    }
}
fn reserved(response: Response) -> String {
    let Response::Reserved { runtime_id } = response else {
        panic!("expected reservation")
    };
    runtime_id
}

#[tokio::test]
async fn owner_capacity_is_atomic_across_origins_and_only_containers_can_scale() {
    let f = Fixture::new().await;
    let host = host_fixture(
        &f,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    let vm = Resource::Vm {
        id: "vm-example".into(),
    };
    let a = host
        .reserve("origin-a", &reservation("a", vm.clone()), 2, false)
        .unwrap();
    let b = host
        .reserve("origin-b", &reservation("b", vm.clone()), 2, false)
        .unwrap();
    assert_ne!(reserved(a), reserved(b));
    assert!(matches!(
        host.reserve("origin-c", &reservation("c", vm), 2, false)
            .unwrap(),
        Response::Full
    ));
    let mut definition = test_container();
    definition.id = uuid::Uuid::from_u128(99);
    definition.max_concurrent_agents = 1;
    definition.allow_auto_scaling = true;
    let resource = Resource::Container { definition };
    let first = reserved(
        host.reserve("origin-a", &reservation("first", resource.clone()), 1, true)
            .unwrap(),
    );
    let second = reserved(
        host.reserve("origin-a", &reservation("second", resource), 1, true)
            .unwrap(),
    );
    assert_ne!(first, second);
}

#[tokio::test]
async fn concurrent_reservations_and_lost_launch_reply_do_not_duplicate_processes() {
    let f = Fixture::new().await;
    let launcher = Arc::new(CountingLauncher {
        launches: AtomicUsize::new(0),
        fail: true,
    });
    let host = host_fixture(&f, launcher.clone());
    let request = reservation(
        "launch-example",
        Resource::Vm {
            id: "vm-launch-example".into(),
        },
    );
    let tasks = (0..8)
        .map(|_| {
            let h = host.clone();
            let r = request.clone();
            std::thread::spawn(move || reserved(h.reserve("origin-a", &r, 1, false).unwrap()))
        })
        .collect::<Vec<_>>();
    let ids = tasks
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect::<Vec<_>>();
    assert!(ids.iter().all(|id| id == &ids[0]));
    let runtime_id = ids[0].clone();
    host.call(
        "origin-a",
        Request::Prepare {
            runtime_id: runtime_id.clone(),
        },
    )
    .await
    .unwrap();
    let launch = Request::Launch {
        runtime_id: runtime_id.clone(),
        bootstrap: Bootstrap {
            endpoint: "ws://example.test/v1/runners/connect".into(),
            enrollment_token: "example-enrollment".into(),
            expires_at_ms: crate::runner::now() + 60_000,
        },
    };
    assert!(host.call("origin-a", launch.clone()).await.is_err());
    let reopened = host_fixture(&f, launcher.clone());
    assert!(matches!(
        reopened.call("origin-a", launch).await.unwrap(),
        Response::Launched
    ));
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
    assert!(matches!(
        reopened
            .reserve(
                "origin-b",
                &reservation("another", request.resource.clone()),
                1,
                false
            )
            .unwrap(),
        Response::Full
    ));
    assert!(
        reopened
            .call("wrong-origin", Request::Prepare { runtime_id })
            .await
            .is_err()
    );
    reopened
        .call(
            "origin-a",
            Request::Release {
                assignment_id: "launch-example".into(),
            },
        )
        .await
        .unwrap();
    assert!(reopened.reserve("origin-a", &request, 1, false).is_err());
}
