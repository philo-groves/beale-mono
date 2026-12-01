use super::*;
use beale_contracts::{swarm_allocation::*, swarm_container::*};
use beale_fleet::{
    allocation::{Allocator, CapacityFuture, CapacitySource},
    docker::*,
};
use beale_storage::{fleet_allocation::AllocationStore, swarm_state::SwarmStore};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
struct OneSlot;

#[tokio::test]
async fn native_claim_contention_reenters_admission_without_blocking_the_child() {
    use beale_contracts::{swarm_local::*, swarms::*};
    use beale_storage::swarm_state::{LocalModel, LocalSettings};
    // Cover both normal release and a restart between release and requeue.
    for interrupted in [false, true] {
        let (root, state, request, server) = regression_session(Router::new()).await;
        let store = SwarmStore::open(state.db.clone()).unwrap();
        let saved = store
            .create_scan(
                ScanConfig {
                    version: VERSION,
                    scan_id: "scan-contention-example".into(),
                    workspace_id: request.workspace_id.clone(),
                    mode: ScanMode::Swarm {
                        snapshot: Box::new(beale_swarms::BASIC_SWARM.snapshot.clone()),
                    },
                    authorized_scope: "Synthetic example.test fixture".into(),
                    enabled_tools: vec![],
                    provider_routes: vec![],
                    destinations: vec![],
                    pacing: vec![],
                    retention: RetentionPolicy::default(),
                },
                true,
                true,
            )
            .unwrap();
        let scan = &saved.config.scan_id;
        research_files::capture(&state, scan, &request.workspace_id).unwrap();
        store
            .local_initialize(
                scan,
                LocalSettings {
                    models: vec![LocalModel {
                        profile: "leader".into(),
                        provider: request.provider,
                        method: request.method,
                        model: request.model.clone(),
                    }],
                    reasoning_effort: 0,
                },
                "Coordinate synthetic fixture",
            )
            .unwrap();
        let leader = store
            .local_claim(scan, &saved.agents[0].summary.id, 1, 64)
            .unwrap()
            .unwrap();
        let child = store
            .local_dispatch(
                &leader,
                "spawn-contention-example",
                SwarmCommand::Spawn(Spawn {
                    handoff_id: None,
                    profile: ProfileRef {
                        id: "research_deputy".into(),
                        revision: 1,
                    },
                    task: Task {
                        question: "Inspect synthetic fixture".into(),
                        completion_criteria: vec!["Return evidence".into()],
                        evidence_refs: vec![],
                    },
                    independent: false,
                }),
                Admission::Ready,
            )
            .unwrap()["child_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let saved = store.load(scan, true).unwrap();
        let first = distributed::local_allocation::reserve(&state, &saved, &child, &None)
            .await
            .unwrap()
            .unwrap();
        // Scale the production gate down to one slot, already held by the leader.
        assert!(store.local_claim(scan, &child, 2, 1).unwrap().is_none());
        let ledger = AllocationStore::open(state.db.clone()).unwrap();
        if interrupted {
            ledger.confirm_stopped(&first.id, true).unwrap();
        } else {
            distributed::local_allocation::unclaimed(&state, &first).unwrap();
        }
        let id = first.id.clone();
        drop(first);
        let retry = distributed::local_allocation::reserve(&state, &saved, &child, &None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retry.id, id);
        assert_eq!(
            ledger.allocation(&id).unwrap().phase,
            AllocationPhase::Reserved
        );
        let turn = store.local_claim(scan, &child, 3, 2).unwrap().unwrap();
        distributed::local_allocation::bind(&state, &retry, &turn).unwrap();
        assert_eq!(
            ledger.allocation(&id).unwrap().phase,
            AllocationPhase::Started
        );
        // Even a stale scheduler snapshot cannot requeue a bound native attempt.
        ledger.confirm_stopped(&id, true).unwrap();
        drop(retry);
        assert!(
            distributed::local_allocation::reserve(&state, &saved, &child, &None)
                .await
                .is_err()
        );
        server.abort();
        let _ = server.await;
        drop(ledger);
        drop(store);
        drop(state);
        let path = root.canonicalize().unwrap();
        assert!(path.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        std::fs::remove_dir_all(path).unwrap();
    }
}
impl CapacitySource for OneSlot {
    fn measure<'a>(&'a self, _: &'a DockerEnvironments, _: &'a [Allocation]) -> CapacityFuture<'a> {
        Box::pin(async {
            Ok(Capacity {
                domain: "docker".into(),
                observed_at_ms: Allocator::now(),
                available_memory: RAM_FLOOR + DEFAULT_MEMORY + 1,
                storage: BTreeMap::from([("disk-example".into(), 128 * 1024 * 1024 * 1024)]),
                measured_memory: BTreeMap::new(),
                measured_storage: BTreeSet::new(),
            })
        })
    }
}
#[tokio::test]
#[ignore = "requires Docker, portable worker runtime, and synthetic host gateway"]
async fn docker_one_slot_deputy_yields_worker_completes_and_parent_resumes() {
    one_slot(false).await;
}
#[tokio::test]
#[ignore = "requires Docker, portable worker runtime, and synthetic host gateway"]
async fn docker_accepted_child_queues_when_competitor_takes_yielded_slot() {
    one_slot(true).await;
}
struct Contention {
    store: AllocationStore,
    injected: AtomicBool,
    queued: Arc<AtomicBool>,
}
impl CapacitySource for Contention {
    fn measure<'a>(
        &'a self,
        env: &'a DockerEnvironments,
        allocations: &'a [Allocation],
    ) -> CapacityFuture<'a> {
        Box::pin(async move {
            let capacity = OneSlot.measure(env, allocations).await?;
            if let Some(parent) = allocations.iter().find(|a| {
                a.request.domain == "docker"
                    && a.execution.is_some()
                    && a.phase == AllocationPhase::Retained
            }) && self
                .store
                .environment(&parent.request.instance)?
                .checkpoint_confirmed
                && !self.injected.swap(true, Ordering::SeqCst)
            {
                let mut contender = parent.request.clone();
                contender.id = "competitor-example".into();
                contender.scan = "competing-scan-example".into();
                contender.agent = "competing-agent-example".into();
                contender.instance = uuid::Uuid::new_v4().to_string();
                contender.release_parent = None;
                self.store.enqueue(contender, &capacity, Allocator::now())?;
                self.store
                    .admit_next(&capacity, Allocator::now())?
                    .expect("competitor acquired released slot");
            }
            if self.injected.load(Ordering::SeqCst)
                && allocations.iter().any(|a| {
                    a.request.domain == "docker"
                        && a.request.id != "competitor-example"
                        && a.phase == AllocationPhase::Queued
                })
                && !self.queued.swap(true, Ordering::SeqCst)
            {
                self.store.confirm_stopped("competitor-example", true)?;
                self.store.cancel_queued("competitor-example")?;
            }
            Ok(capacity)
        })
    }
}
async fn one_slot(contention: bool) {
    let leader_spawn = Arc::new(AtomicBool::new(false));
    let deputy_spawn = Arc::new(AtomicBool::new(false));
    let deputy_calls = Arc::new(AtomicUsize::new(0));
    let worker_calls = Arc::new(AtomicUsize::new(0));
    let (ls, ds, dc, wc) = (
        leader_spawn.clone(),
        deputy_spawn.clone(),
        deputy_calls.clone(),
        worker_calls.clone(),
    );
    let provider=Router::new().route("/v1/chat/completions",axum::routing::post(move |axum::Json(body):axum::Json<Value>|{
        let(ls,ds,dc,wc)=(ls.clone(),ds.clone(),dc.clone(),wc.clone());async move {
            let system=body["messages"][0]["content"].as_str().unwrap();
            let spawn=|profile:&str|json!({"tool_calls":[{"index":0,"id":format!("spawn-{profile}"),"type":"function","function":{"name":"swarm_spawn_subagent","arguments":json!({"profile":{"id":profile,"revision":1},"task":{"question":"Inspect synthetic example fixture","completion_criteria":["Return a synthetic result"],"evidence_refs":[]},"independent":false}).to_string()}}]});
            let delta=if system.contains("host-side reviewer") {json!({"content":json!({"decision":"approved","reason":"Synthetic managerial delegation"}).to_string()})}
            else if system.contains("Role: Worker") {wc.fetch_add(1,Ordering::SeqCst);json!({"content":"worker result example"})}
            else if system.contains("Role: Deputy") {dc.fetch_add(1,Ordering::SeqCst);if !ds.swap(true,Ordering::SeqCst){spawn("mapper")}else{json!({"content":"Deputy consumed the synthetic worker result"})}}
            else if !ls.swap(true,Ordering::SeqCst){spawn("research_deputy")}else{json!({"content":"Coordinator accepted synthetic progress"})};
            let chunk=json!({"choices":[{"delta":delta}]}); ([("content-type","text/event-stream")],format!("data: {chunk}\n\ndata: [DONE]\n\n"))
        }
    }));
    let (root, mut state, mut request, provider) = regression_session(provider).await;
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    let origin = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    state.fleet_origin = Some(origin.clone());
    // Containers reach this loopback-addressed leader through the production
    // container host alias; the listener accepts the bridge as well.
    let env = DockerEnvironments::new(
        Docker::new(
            std::env::var_os("BEALE_DOCKER_CLI")
                .unwrap_or_else(|| "docker".into())
                .into(),
        ),
        DockerStore::open(state.db.clone()).unwrap(),
        root.join("fleet"),
        Some(std::env::var_os("BEALE_CONTAINER_RUNTIME").unwrap().into()),
    )
    .unwrap();
    env.store
        .save_configuration(ImageConfiguration {
            version: 1,
            id: "image-example".into(),
            revision: 1,
            image: "alpine:3.22".into(),
            architecture: LinuxArchitecture::Amd64,
            used_for: Default::default(),
            allow_auto_scaling: true,
            options: ContainerOptions {
                startup: StartupMode::ImageDefault,
                command: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    "exec tail -f /dev/null".into(),
                ],
                ..Default::default()
            },
        })
        .unwrap();
    let queued = Arc::new(AtomicBool::new(false));
    let capacity: Arc<dyn CapacitySource> = if contention {
        Arc::new(Contention {
            store: AllocationStore::open(state.db.clone()).unwrap(),
            injected: AtomicBool::new(false),
            queued: queued.clone(),
        })
    } else {
        Arc::new(OneSlot)
    };
    let allocator = Allocator::new(state.db.clone(), env.clone(), capacity).unwrap();
    let token = "a".repeat(64);
    beale_fleet::FleetCoordinationStore::open(state.db.clone())
        .unwrap()
        .save_local_endpoint(&origin, &token)
        .unwrap();
    let backend = Arc::new(crate::distributed::peer_host::AssignedWorkerBackend::new(
        root.join("fleet"),
        Arc::new(crate::distributed::docker::AllocatedDockerBackend(
            allocator.clone(),
        )),
    ));
    let app = crate::distributed::router()
        .with_state(state.clone())
        .merge(beale_fleet::worker_host::router(
            token.clone(),
            state.db.clone(),
            root.join("fleet"),
            backend.clone(),
        ))
        .merge(beale_fleet::allocation::http::router(
            token,
            allocator.clone(),
        ));
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let maintenance = allocator.start_maintenance();
    let recovery =
        beale_fleet::worker_host::start_recovery(state.db.clone(), root.join("fleet"), backend);
    request.swarm_destinations = vec![beale_contracts::v1::SwarmDestination {
        host_id: env.store.host().into(),
        configuration_id: "image-example".into(),
    }];
    let detail = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        crate::hierarchy::run(state.clone(), request, None, None),
    )
    .await
    .unwrap()
    .unwrap();
    let saved = SwarmStore::open(state.db.clone())
        .unwrap()
        .load(&detail.summary.unwrap().id, true)
        .unwrap();
    assert_eq!(worker_calls.load(Ordering::SeqCst), 1);
    assert_eq!(queued.load(Ordering::SeqCst), contention);
    assert!(deputy_calls.load(Ordering::SeqCst) >= 2);
    let deputy = saved
        .agents
        .iter()
        .find(|a| a.summary.role == beale_contracts::swarms::Role::Deputy)
        .unwrap();
    assert_eq!(
        saved
            .attempts
            .iter()
            .filter(|a| a.agent_id == deputy.summary.id)
            .count(),
        2
    );
    assert!(saved.ended_at_ms.is_some());
    let rows = AllocationStore::open(state.db.clone())
        .unwrap()
        .allocations()
        .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|a| a.request.domain == "docker" && a.request.id != "competitor-example")
            .count(),
        3
    );
    assert!(
        rows.iter()
            .filter(|a| a.request.id != "competitor-example")
            .all(|a| if a.request.domain == "docker" {
                a.phase == AllocationPhase::Retained
            } else {
                a.request.domain == "canonical-storage" && a.phase == AllocationPhase::Canceled
            })
    );
    assert_eq!(
        allocator.store.environments().unwrap().len(),
        if contention { 3 } else { 2 }
    );
    for environment in allocator.store.environments().unwrap() {
        assert!(environment.checkpoint_confirmed && environment.pending_outputs.is_empty());
        allocator
            .store
            .retention(
                &environment.instance,
                environment.generation,
                RetentionAction::ClaimDelete { now: true },
                Allocator::now(),
            )
            .unwrap();
    }
    allocator.cleanup().await.unwrap();
    maintenance.abort();
    recovery.abort();
    server.abort();
    provider.abort();
    let _ = maintenance.await;
    let _ = recovery.await;
    let _ = server.await;
    let _ = provider.await;
    drop(allocator);
    drop(env);
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}
