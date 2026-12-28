use super::*;
use beale_contracts::{
    compute::*,
    swarm_compute::{Machine, Request, Reservation, Resource, Response, Snapshot},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
fn local_only_and_child_purpose_do_not_inherit_the_lead_guest_route() {
    // Validation does not need any virtualization inventory for Local Only.
    assert!(
        allocation::runs_on_host(
            &Inventory {
                clusters: vec![],
                containers: vec![]
            },
            &Selection::default(),
            "workspace-example",
            Purpose::Validation
        )
        .unwrap()
    );
    let guest = cluster(vec![MemberId::Vm {
        host: "local".into(),
        id: "vm-example".into(),
    }]);
    let inventory = Inventory {
        clusters: vec![guest.clone()],
        containers: vec![],
    };
    let selection = Selection {
        lead: Some(guest.id),
        validation: Some(guest.id),
        ..Default::default()
    };
    assert!(
        allocation::runs_on_host(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap()
    );
    assert!(
        !allocation::runs_on_host(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Validation
        )
        .unwrap()
    );
    assert!(
        !allocation::runs_on_host(
            &inventory,
            &Selection {
                agent: Some(guest.id),
                ..Default::default()
            },
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap()
    );
    assert!(
        allocation::runs_on_host(
            &inventory,
            &Selection {
                discovery: Some(uuid::Uuid::from_u128(999)),
                ..Default::default()
            },
            "workspace-example",
            Purpose::Discovery
        )
        .is_err()
    );
    let local = cluster(vec![MemberId::Server {
        id: LOCAL_HOST.into(),
    }]);
    assert!(
        !allocation::runs_on_host(
            &Inventory {
                clusters: vec![local.clone()],
                containers: vec![]
            },
            &Selection::for_purpose(Some(local.id), Purpose::Discovery),
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap()
    );
    let mixed = cluster(vec![
        MemberId::Server {
            id: LOCAL_HOST.into(),
        },
        MemberId::Vm {
            host: LOCAL_HOST.into(),
            id: "vm-example".into(),
        },
    ]);
    assert!(
        !allocation::runs_on_host(
            &Inventory {
                clusters: vec![mixed.clone()],
                containers: vec![]
            },
            &Selection::for_purpose(Some(mixed.id), Purpose::Discovery),
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap()
    );
    assert_eq!(
        allocation::eligible_hosts(
            &Inventory {
                clusters: vec![mixed.clone()],
                containers: vec![]
            },
            &Selection::for_purpose(Some(mixed.id), Purpose::Discovery),
            "workspace-example",
            Purpose::Discovery,
        )
        .unwrap(),
        [LOCAL_HOST]
    );
}

#[test]
fn warm_vms_are_reused_before_cold_vms_but_still_precede_containers() {
    let inventory = Inventory {
        clusters: vec![cluster(vec![
            MemberId::Vm {
                host: "local".into(),
                id: "vm-example".into(),
            },
            MemberId::Vm {
                host: "local".into(),
                id: "a-cold-vm".into(),
            },
            MemberId::Container {
                id: test_container().id,
            },
        ])],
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
        &Selection {
            discovery: Some(inventory.clusters[0].id),
            ..Default::default()
        },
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

#[test]
fn shared_container_candidates_rank_available_app_servers() {
    let mut container = test_container();
    container.hosts = vec![LOCAL_HOST.into(), "server-example".into()];
    let selected = cluster(vec![MemberId::Container { id: container.id }]);
    let inventory = Inventory {
        clusters: vec![selected.clone()],
        containers: vec![container.clone()],
    };
    let selection = Selection::for_purpose(Some(selected.id), Purpose::Discovery);
    assert_eq!(
        allocation::eligible_hosts(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap(),
        [LOCAL_HOST, "server-example"]
    );
    let candidates = allocation::candidates(
        &inventory,
        &selection,
        "workspace-example",
        Purpose::Discovery,
        vec![
            (LOCAL_HOST.into(), snapshot(2, 2)),
            ("server-example".into(), snapshot(8, 8)),
        ],
    )
    .unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.host.as_str())
            .collect::<Vec<_>>(),
        ["server-example", LOCAL_HOST]
    );
    assert!(candidates.iter().all(|candidate| matches!(&candidate.resource, Resource::Container { definition } if definition.id == container.id)));
}

struct MissingGuestRoute {
    inner: Arc<dyn allocation::Hosts>,
    local_available: bool,
}

impl allocation::Hosts for MissingGuestRoute {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            // Rank the unroutable peer ahead of the usable local resource.
            if host == "server-example" && matches!(request, Request::Snapshot) {
                return Ok(Response::Snapshot(snapshot(4096, 8192)));
            }
            assert!(host != "server-example", "unroutable peer was provisioned");
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        if host != LOCAL_HOST || !self.local_available {
            return Err(SetupError::Endpoint.into());
        }
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn missing_guest_route_falls_back_only_before_placement_is_persisted() {
    for (local_available, pinned) in [(true, false), (false, false), (true, true)] {
        let mut f = Fixture::with_limit(2).await;
        let remote = Container {
            id: uuid::Uuid::from_u128(3),
            host: "server-example".into(),
            ..test_container()
        };
        for edit in [
            Edit::SaveContainer(remote.clone()),
            Edit::SaveCluster(cluster(vec![
                MemberId::Container { id: remote.id },
                MemberId::Container {
                    id: test_container().id,
                },
            ])),
        ] {
            f.service
                .db
                .edit_compute_inventory(Mutation {
                    expected_revision: f.service.db.compute_inventory().unwrap().revision,
                    edit,
                })
                .unwrap();
        }
        f.service.allocator.hosts = Arc::new(MissingGuestRoute {
            inner: f.service.allocator.hosts.clone(),
            local_available,
        });
        let mut assignment = f.root.clone();
        assignment.lease.assignment_id = "route-fallback-example".into();
        if pinned {
            let candidate = allocation::Candidate {
                host: remote.host.clone(),
                resource: Resource::Container { definition: remote },
            };
            f.service
                .db
                .with_connection(|db| {
                    db.execute(
                    "INSERT INTO swarm_compute_placements(assignment_id,candidate) VALUES(?1,?2)",
                    params![assignment.lease.assignment_id, serde_json::to_string(&candidate)?],
                )?;
                    Ok(())
                })
                .unwrap();
        }
        let result = f.service.allocator.allocate(&assignment).await;
        if local_available && !pinned {
            assert_eq!(result.unwrap(), Some(f.root.runner_id.clone()));
        } else {
            assert!(matches!(
                result.unwrap_err().downcast_ref::<SetupError>(),
                Some(SetupError::Endpoint)
            ));
        }
        let placement: Option<String> = f
            .service
            .db
            .with_connection(|db| {
                Ok(db
                    .query_row(
                        "SELECT candidate FROM swarm_compute_placements WHERE assignment_id=?1",
                        [&assignment.lease.assignment_id],
                        |r| r.get(0),
                    )
                    .optional()?)
            })
            .unwrap();
        let owner = placement.map(|encoded| {
            serde_json::from_str::<allocation::Candidate>(&encoded)
                .unwrap()
                .host
        });
        assert_eq!(
            owner.as_deref(),
            if pinned {
                Some("server-example")
            } else if local_available {
                Some(LOCAL_HOST)
            } else {
                None
            }
        );
    }
}

struct LostReserve {
    inner: Arc<dyn allocation::Hosts>,
    lost: std::sync::atomic::AtomicBool,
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
pub(super) fn cluster(members: Vec<MemberId>) -> Cluster {
    Cluster {
        id: uuid::Uuid::from_u128(2),
        name: "Example cluster".into(),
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
fn top_level_compute_is_independent_of_worker_purpose_flags() {
    let selected = cluster(vec![MemberId::Vm {
        host: "local".into(),
        id: "vm-example".into(),
    }]);
    let id = selected.id;
    let inventory = Inventory {
        clusters: vec![selected],
        containers: vec![],
    };
    let mut state = snapshot(1024, 2048);
    state.machines[0].discovery = false;
    state.machines[0].validation = false;
    let selected = allocation::candidates(
        &inventory,
        &Selection {
            agent: Some(id),
            ..Default::default()
        },
        "workspace-example",
        Purpose::Discovery,
        vec![("local".into(), state.clone())],
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert!(
        allocation::candidates(
            &inventory,
            &Selection {
                discovery: Some(id),
                ..Default::default()
            },
            "workspace-example",
            Purpose::Discovery,
            vec![("local".into(), state)],
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn placement_orders_ram_then_disk_and_vms_before_containers_within_each_server() {
    let cluster = cluster(vec![
        MemberId::Vm {
            host: "server-a".into(),
            id: "vm-example".into(),
        },
        MemberId::Container {
            id: test_container().id,
        },
        MemberId::Vm {
            host: "server-b".into(),
            id: "vm-example".into(),
        },
        MemberId::Container {
            id: uuid::Uuid::from_u128(3),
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
        ..Default::default()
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
fn explicit_membership_and_workspace_are_required_and_local_is_local() {
    let mut c = cluster(vec![MemberId::Container {
        id: test_container().id,
    }]);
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
        ..Default::default()
    };
    assert_eq!(
        allocation::eligible_hosts(
            &inventory,
            &selection,
            "workspace-example",
            Purpose::Discovery
        )
        .unwrap(),
        ["local"]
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
    assert!(local.is_empty());
    assert!(
        allocation::runs_on_host(
            &inventory,
            &Selection::default(),
            "other-workspace",
            Purpose::Discovery
        )
        .unwrap()
    );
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
                "INSERT OR REPLACE INTO session_compute VALUES('session-example',?1)",
                [serde_json::to_string(&Selection {
                    validation: Some(c.id),
                    ..Default::default()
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

struct RestartableLauncher {
    db: HostDatabase,
    stopped: AtomicBool,
    launches: AtomicUsize,
    expire_bootstrap_on_prepare: bool,
}
impl host::Launcher for RestartableLauncher {
    fn stopped<'a>(
        &'a self,
        _id: &'a str,
        _resource: &'a Resource,
    ) -> futures_util::future::BoxFuture<'a, Result<bool>> {
        Box::pin(async move { Ok(self.stopped.load(Ordering::SeqCst)) })
    }
    fn prepare<'a>(
        &'a self,
        id: &'a str,
        _resource: &'a Resource,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.stopped.store(false, Ordering::SeqCst);
            if self.expire_bootstrap_on_prepare {
                self.db.with_connection(|db| {
                    db.execute(
                        "UPDATE swarm_compute_bootstraps SET document=json_set(document,'$.expires_at_ms',0) WHERE runner_id=(SELECT runner_id FROM swarm_compute_runners WHERE runtime_id=?1)",
                        [id],
                    )?;
                    Ok(())
                })?;
            }
            Ok(())
        })
    }
    fn launch<'a>(
        &'a self,
        id: &'a str,
        _resource: &'a Resource,
        bootstrap: Bootstrap,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            ensure!(bootstrap.expires_at_ms > crate::runner::now());
            self.launches.fetch_add(1, Ordering::SeqCst);
            let hello = Hello {
                instance_id: bootstrap
                    .replacement_instance
                    .unwrap_or_else(|| "initial-process-example".into()),
                os: GuestOs::Linux,
                architecture: Architecture::X86_64,
                environment: Environment::Container,
                capabilities: vec![
                    LOOP_CAPABILITY.into(),
                    TOOLS_CAPABILITY.into(),
                    beale_contracts::swarm::artifacts::CAPABILITY.into(),
                ],
            };
            self.db.with_connection(|db| {
                db.execute(
                    "UPDATE runner_hosts SET hello=?2 WHERE resource_id=?1",
                    params![id, serde_json::to_string(&hello)?],
                )?;
                Ok(())
            })
        })
    }
}

#[tokio::test]
async fn stopped_container_restarts_with_fenced_assignment() {
    let mut f = Fixture::new().await;
    let launcher = Arc::new(RestartableLauncher {
        db: f.service.db.clone(),
        stopped: AtomicBool::new(false),
        launches: AtomicUsize::new(0),
        expire_bootstrap_on_prepare: true,
    });
    f.service.allocator.hosts = Arc::new(FakeHosts(host_fixture(&f, launcher.clone())));
    let first = f.root.clone();
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 0);
    let mut stale = first.clone();
    stale.lease_expires_at_ms = crate::runner::now() - 1;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![first.lease.assignment_id, serde_json::to_string(&stale)?],
            )?;
            Ok(())
        })
        .unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 0);
    assert_eq!(
        f.assignment(&first.lease.assignment_id).lease.epoch,
        first.lease.epoch
    );
    launcher.stopped.store(true, Ordering::SeqCst);
    f.service.tick().await.unwrap();
    let recovered = f.assignment(&first.lease.assignment_id);
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
    assert_eq!(recovered.lease.epoch, first.lease.epoch + 1);
    assert!(recovered.lease_expires_at_ms > crate::runner::now());
    assert_ne!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&first.agent_id)
            .unwrap()
            .status,
        AgentStatus::Uncertain,
    );
}

#[tokio::test]
async fn stopped_vm_restarts_with_fenced_assignment() {
    let mut f = Fixture::new().await;
    let launcher = Arc::new(RestartableLauncher {
        db: f.service.db.clone(),
        stopped: AtomicBool::new(true),
        launches: AtomicUsize::new(0),
        expire_bootstrap_on_prepare: false,
    });
    f.service.allocator.hosts = Arc::new(FakeHosts(host_fixture(&f, launcher.clone())));
    let assignment = f.root.clone();
    f.service
        .db
        .with_connection(|db| {
            let (encoded, runtime_id): (String, String) = db.query_row(
                "SELECT candidate,runtime_id FROM swarm_compute_placements WHERE assignment_id=?1",
                [&assignment.lease.assignment_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let mut candidate: allocation::Candidate = serde_json::from_str(&encoded)?;
            candidate.resource = Resource::Vm {
                id: "vm-example".into(),
            };
            db.execute(
                "UPDATE swarm_compute_placements SET candidate=?2 WHERE assignment_id=?1",
                params![
                    assignment.lease.assignment_id,
                    serde_json::to_string(&candidate)?
                ],
            )?;
            db.execute(
                "UPDATE swarm_compute_instances SET resource=?2 WHERE id=?1",
                params![runtime_id, serde_json::to_string(&candidate.resource)?],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.service
            .allocator
            .recover_stopped(&assignment.lease.assignment_id)
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
    assert_eq!(
        f.assignment(&assignment.lease.assignment_id).lease.epoch,
        assignment.lease.epoch + 1
    );
}

struct UnavailableStopped {
    inner: Arc<dyn allocation::Hosts>,
    probes: AtomicUsize,
}

struct SlowStopped {
    inner: Arc<dyn allocation::Hosts>,
}
impl allocation::Hosts for SlowStopped {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Stopped { .. }) {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn slow_guest_recovery_does_not_block_scheduler_pass() {
    let mut f = Fixture::new().await;
    f.service.allocator.hosts = Arc::new(SlowStopped {
        inner: f.service.allocator.hosts.clone(),
    });
    let id = &f.root.lease.assignment_id;
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(100),
            f.service.recover_guest(id)
        )
        .await
        .unwrap()
        .unwrap()
        .is_none()
    );
    assert!(f.service.recover_guest(id).await.unwrap().is_none());
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert!(f.service.recover_guest(id).await.unwrap().is_some());
}
impl allocation::Hosts for UnavailableStopped {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Stopped { .. }) {
                self.probes.fetch_add(1, Ordering::SeqCst);
                anyhow::bail!("synthetic manager timeout");
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn unavailable_guest_manager_is_not_probed_on_every_scheduler_pass() {
    let mut f = Fixture::new().await;
    let unavailable = Arc::new(UnavailableStopped {
        inner: f.service.allocator.hosts.clone(),
        probes: AtomicUsize::new(0),
    });
    f.service.allocator.hosts = unavailable.clone();
    let id = &f.root.lease.assignment_id;
    let error = f.service.allocator.recover_stopped(id).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<SetupError>(),
        Some(&SetupError::Manager)
    );
    assert_eq!(f.service.allocator.recover_stopped(id).await.unwrap(), None);
    assert_eq!(unavailable.probes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn unavailable_guest_manager_does_not_place_work_on_stale_runner() {
    let mut f = Fixture::new().await;
    let unavailable = Arc::new(UnavailableStopped {
        inner: f.service.allocator.hosts.clone(),
        probes: AtomicUsize::new(0),
    });
    f.service.allocator.hosts = unavailable.clone();
    assert!(
        f.service
            .allocator
            .recover_stopped(&f.root.lease.assignment_id)
            .await
            .is_err()
    );

    let mut next = f.root.clone();
    next.lease.assignment_id = "next-assignment-example".into();
    next.agent_id = "next-agent-example".into();
    assert!(f.service.allocator.allocate(&next).await.unwrap().is_none());
    assert_eq!(unavailable.probes.load(Ordering::SeqCst), 1);
    assert!(
        f.service
            .journal
            .observation(&next.lease.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
}

struct SlowUnavailableStopped {
    inner: Arc<dyn allocation::Hosts>,
    probes: AtomicUsize,
}
impl allocation::Hosts for SlowUnavailableStopped {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Stopped { .. }) {
                self.probes.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                anyhow::bail!("synthetic manager timeout");
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn concurrent_placements_share_failed_guest_probe_backoff() {
    let mut f = Fixture::new().await;
    let unavailable = Arc::new(SlowUnavailableStopped {
        inner: f.service.allocator.hosts.clone(),
        probes: AtomicUsize::new(0),
    });
    f.service.allocator.hosts = unavailable.clone();
    f.service.db.with_connection(|db| {
        db.execute(
            "INSERT INTO swarm_compute_placements(assignment_id,candidate,runtime_id,runner_id,renewed_at)
             SELECT 'second-assignment-example',candidate,runtime_id,runner_id,renewed_at
             FROM swarm_compute_placements WHERE assignment_id=?1",
            [&f.root.lease.assignment_id],
        )?;
        Ok(())
    }).unwrap();
    let (first, second) = tokio::join!(
        f.service
            .allocator
            .recover_stopped(&f.root.lease.assignment_id),
        f.service
            .allocator
            .recover_stopped("second-assignment-example")
    );
    assert!(first.is_err() || second.is_err());
    assert!(first.unwrap_or(None).is_none() || second.unwrap_or(None).is_none());
    assert_eq!(unavailable.probes.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn interrupted_container_replacement_reuses_its_fenced_identity() {
    let mut f = Fixture::new().await;
    let launcher = Arc::new(RestartableLauncher {
        db: f.service.db.clone(),
        stopped: AtomicBool::new(false),
        launches: AtomicUsize::new(0),
        expire_bootstrap_on_prepare: false,
    });
    f.service.allocator.hosts = Arc::new(FakeHosts(host_fixture(&f, launcher.clone())));
    let assignment = f.root.clone();
    launcher.stopped.store(true, Ordering::SeqCst);
    let runtime_id: String = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT runtime_id FROM swarm_compute_placements WHERE assignment_id=?1",
                [&assignment.lease.assignment_id],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    let previous = f
        .service
        .journal
        .descriptor(&assignment.runner_id)
        .unwrap()
        .unwrap();
    let next = uuid::Uuid::new_v4().to_string();
    f.service
        .journal
        .replace_process(
            crate::runner::ProcessReplacement {
                runner_id: &assignment.runner_id,
                resource_id: &runtime_id,
                previous_instance: &previous.instance_id,
                replacement_instance: &next,
                endpoint: "ws://example.test/v1/runners/connect",
            },
            crate::runner::now(),
        )
        .unwrap();
    assert_eq!(
        f.service
            .journal
            .pending_instance(&assignment.runner_id)
            .unwrap(),
        Some(next.clone())
    );
    assert!(
        f.service
            .allocator
            .recover_stopped(&assignment.lease.assignment_id)
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
    assert_eq!(
        f.assignment(&assignment.lease.assignment_id).lease.epoch,
        assignment.lease.epoch + 1
    );
    assert_eq!(
        f.service
            .journal
            .descriptor(&assignment.runner_id)
            .unwrap()
            .unwrap()
            .instance_id,
        next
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
    let version = beale_contracts::swarm_compute::VERSION;
    for (token, version, status) in [
        (&client_token, version, 401),
        (&peer_token, version - 1, 400),
        (&peer_token, version, 200),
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

    let resource = Resource::Container {
        definition: beale_contracts::compute::Container {
            max_concurrent_agents: 2,
            ..test_container()
        },
    };
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO swarm_compute_instances(id,owner,resource_key,resource,prepared) VALUES(?1,?2,?3,?4,0)",
            params!["resource-peer-example", peer_id, resource.key(), serde_json::to_string(&resource)?])?;
        Ok(())
    }).unwrap();
    let response = app
        .oneshot(
            axum::http::Request::post(beale_contracts::swarm_compute::PATH)
                .header("authorization", format!("Bearer {peer_token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    serde_json::to_vec(&beale_contracts::swarm_compute::Envelope {
                        version,
                        request: Request::Topology,
                    })
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let response: Response = serde_json::from_slice(&bytes).unwrap();
    let Response::Topology { instances } = response else {
        panic!("expected topology")
    };
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].id, "resource-peer-example");
    assert_eq!(instances[0].max_concurrent_agents, 2);
    assert!(!instances[0].prepared);
}
impl host::Launcher for CountingLauncher {
    fn host_memory(&self, _root: &std::path::Path) -> (u64, u64) {
        (128 * memory::GIB, 128 * memory::GIB)
    }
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
        effects: Default::default(),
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
async fn shouts_cross_origins_on_one_resource_but_not_other_resources() {
    let fixture = Fixture::new().await;
    let host = host_fixture(
        &fixture,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    host.db.with_connection(|db| {
        for (runtime, owner, assignment, resource_id) in [
            ("runtime-a-example", "origin-a", "assignment-a-example", "vm-shared-example"),
            ("runtime-b-example", "origin-b", "assignment-b-example", "vm-shared-example"),
            ("runtime-c-example", "origin-c", "assignment-c-example", "vm-other-example"),
        ] {
            let resource = Resource::Vm { id: resource_id.into() };
            db.execute("INSERT INTO swarm_compute_instances(id,owner,resource_key,resource,prepared) VALUES(?1,?2,?3,?4,1)",
                params![runtime, owner, resource.key(), serde_json::to_string(&resource)?])?;
            db.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,dispatched_at) VALUES(?1,?2,?3,'{}',1)",
                params![owner, assignment, runtime])?;
        }
        Ok(())
    }).unwrap();
    let post = Request::ShoutPost {
        priority: beale_contracts::swarm::MessagePriority::Urgent,
        assignment_id: "assignment-a-example".into(),
        operation_id: "operation-example".into(),
        agent_id: "agent-a-example".into(),
        role: "worker".into(),
        message: "Synthetic resource notice".into(),
    };
    let Response::ShoutPosted { message: first } =
        host.call("origin-a", post.clone()).await.unwrap()
    else {
        panic!("expected Shout receipt")
    };
    let Response::ShoutPosted { message: replay } = host.call("origin-a", post).await.unwrap()
    else {
        panic!("expected Shout receipt")
    };
    assert_eq!(replay, first);
    assert_eq!(
        first.priority,
        beale_contracts::swarm::MessagePriority::Urgent
    );
    let read = |assignment: &str| Request::ShoutRead {
        priority: None,
        assignment_id: assignment.into(),
        after_sequence: 0,
        limit: 10,
    };
    let Response::Shouts { page } = host
        .call("origin-b", read("assignment-b-example"))
        .await
        .unwrap()
    else {
        panic!("expected Shouts")
    };
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.messages[0].message, "Synthetic resource notice");
    assert_eq!(
        page.messages[0].priority,
        beale_contracts::swarm::MessagePriority::Urgent
    );
    let filtered = |priority| Request::ShoutRead {
        assignment_id: "assignment-b-example".into(),
        after_sequence: 0,
        limit: 10,
        priority: Some(priority),
    };
    let Response::Shouts { page: urgent } = host
        .call(
            "origin-b",
            filtered(beale_contracts::swarm::MessagePriority::Urgent),
        )
        .await
        .unwrap()
    else {
        panic!("expected urgent page")
    };
    assert_eq!(urgent.messages.len(), 1);
    let Response::Shouts { page: standard } = host
        .call(
            "origin-b",
            filtered(beale_contracts::swarm::MessagePriority::Standard),
        )
        .await
        .unwrap()
    else {
        panic!("expected standard page")
    };
    assert!(standard.messages.is_empty());
    let Response::Shouts { page } = host
        .call("origin-c", read("assignment-c-example"))
        .await
        .unwrap()
    else {
        panic!("expected Shouts")
    };
    assert!(page.messages.is_empty());
    assert!(
        host.call("origin-b", read("assignment-a-example"))
            .await
            .is_err()
    );
    host.db
        .with_connection(|db| {
            db.execute(
                "UPDATE swarm_compute_slots SET released=1 WHERE owner='origin-b'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        host.call("origin-b", read("assignment-b-example"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn container_shouts_share_fixed_instances_and_isolate_scaled_instances() {
    let fixture = Fixture::new().await;
    let host = host_fixture(
        &fixture,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    host.db.with_connection(|db| {
        for (runtime, owner, scaled) in [
            ("runtime-fixed-a-example", "origin-a", false),
            ("runtime-fixed-b-example", "origin-b", false),
            ("runtime-scaled-a-example", "origin-c", true),
            ("runtime-scaled-b-example", "origin-d", true),
        ] {
            let mut definition = test_container();
            definition.allow_auto_scaling = scaled;
            definition.id = uuid::Uuid::from_u128(if scaled { 901 } else { 900 });
            let resource = Resource::Container { definition };
            db.execute("INSERT INTO swarm_compute_instances(id,owner,resource_key,resource,prepared) VALUES(?1,?2,?3,?4,1)",
                params![runtime, owner, resource.key(), serde_json::to_string(&resource)?])?;
            db.execute("INSERT INTO swarm_compute_slots(owner,assignment_id,runtime_id,request,dispatched_at) VALUES(?1,?2,?3,'{}',1)",
                params![owner, format!("assignment-{owner}"), runtime])?;
        }
        Ok(())
    }).unwrap();
    for (owner, message) in [
        ("origin-a", "Fixed container notice"),
        ("origin-c", "Scaled container notice"),
    ] {
        host.call(
            owner,
            Request::ShoutPost {
                priority: Default::default(),
                assignment_id: format!("assignment-{owner}"),
                operation_id: "notice-example".into(),
                agent_id: format!("agent-{owner}"),
                role: "worker".into(),
                message: message.into(),
            },
        )
        .await
        .unwrap();
    }
    let read = |owner: &str| Request::ShoutRead {
        priority: None,
        assignment_id: format!("assignment-{owner}"),
        after_sequence: 0,
        limit: 10,
    };
    let Response::Shouts { page: fixed } = host.call("origin-b", read("origin-b")).await.unwrap()
    else {
        panic!("expected fixed Shouts")
    };
    assert_eq!(fixed.messages.len(), 1);
    assert_eq!(fixed.messages[0].message, "Fixed container notice");
    let Response::Shouts { page: scaled } = host.call("origin-d", read("origin-d")).await.unwrap()
    else {
        panic!("expected scaled Shouts")
    };
    assert!(scaled.messages.is_empty());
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
            replacement_instance: None,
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

/// Fails its first launch before any process could have been spawned.
struct UnstartedOnceLauncher {
    launches: AtomicUsize,
}
impl host::Launcher for UnstartedOnceLauncher {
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
            if self.launches.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(anyhow::anyhow!("synthetic staging failure").context(host::NotStarted));
            }
            Ok(())
        })
    }
}

#[tokio::test]
async fn launch_that_never_started_can_be_launched_again() {
    let f = Fixture::new().await;
    let launcher = Arc::new(UnstartedOnceLauncher {
        launches: AtomicUsize::new(0),
    });
    let host = host_fixture(&f, launcher.clone());
    let request = reservation(
        "unstarted-example",
        Resource::Vm {
            id: "vm-unstarted-example".into(),
        },
    );
    let runtime_id = reserved(host.reserve("origin-a", &request, 1, false).unwrap());
    let prepare = Request::Prepare {
        runtime_id: runtime_id.clone(),
    };
    host.call("origin-a", prepare.clone()).await.unwrap();
    let launch = Request::Launch {
        runtime_id,
        bootstrap: Bootstrap {
            endpoint: "ws://example.test/v1/runners/connect".into(),
            enrollment_token: "example-enrollment".into(),
            expires_at_ms: crate::runner::now() + 60_000,
            replacement_instance: None,
        },
    };
    assert!(host.call("origin-a", launch.clone()).await.is_err());
    // The owner reports the runtime as not yet attempted, so the origin
    // launches it again instead of waiting forever.
    assert!(matches!(
        host.call("origin-a", prepare).await.unwrap(),
        Response::Prepared { attempted: false }
    ));
    assert!(matches!(
        host.call("origin-a", launch.clone()).await.unwrap(),
        Response::Launched
    ));
    assert!(matches!(
        host.call("origin-a", launch).await.unwrap(),
        Response::Launched
    ));
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn released_idle_launch_is_not_repeated_without_proof_it_stopped() {
    let f = Fixture::new().await;
    let launcher = Arc::new(CountingLauncher {
        launches: AtomicUsize::new(0),
        fail: false,
    });
    let host = host_fixture(&f, launcher.clone());
    let vm = Resource::Vm {
        id: "vm-idle-example".into(),
    };
    let first = reservation("idle-first-example", vm.clone());
    let runtime_id = reserved(host.reserve("origin-a", &first, 1, false).unwrap());
    host.call(
        "origin-a",
        Request::Prepare {
            runtime_id: runtime_id.clone(),
        },
    )
    .await
    .unwrap();
    host.call(
        "origin-a",
        Request::Launch {
            runtime_id: runtime_id.clone(),
            bootstrap: Bootstrap {
                endpoint: "ws://example.test/v1/runners/connect".into(),
                enrollment_token: "example-enrollment".into(),
                expires_at_ms: crate::runner::now() + 60_000,
                replacement_instance: None,
            },
        },
    )
    .await
    .unwrap();
    host.call(
        "origin-a",
        Request::Release {
            assignment_id: first.assignment_id,
        },
    )
    .await
    .unwrap();
    let next = reservation("idle-next-example", vm);
    assert_eq!(
        reserved(host.reserve("origin-a", &next, 1, false).unwrap()),
        runtime_id
    );
    assert!(matches!(
        host.call("origin-a", Request::Prepare { runtime_id })
            .await
            .unwrap(),
        Response::Prepared { attempted: true }
    ));
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
}

fn age_slots(host: &host::Host, filter: &str) {
    host.db
        .with_connection(|db| {
            db.execute(
                &format!("UPDATE swarm_compute_slots SET renewed_at=1 WHERE {filter}"),
                [],
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn unrenewed_reservations_expire_and_repeating_a_reservation_renews_it() {
    let f = Fixture::new().await;
    let host = host_fixture(
        &f,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    let vm = Resource::Vm {
        id: "vm-expiry-example".into(),
    };
    let kept = reservation("kept", vm.clone());
    let leaked = reservation("leaked", vm.clone());
    host.reserve("origin-a", &kept, 2, false).unwrap();
    host.reserve("origin-b", &leaked, 2, false).unwrap();
    let waiting = reservation("waiting", vm.clone());
    assert!(matches!(
        host.reserve("origin-c", &waiting, 2, false).unwrap(),
        Response::Full
    ));
    // Both reservations go stale; only one origin is still placing its work.
    age_slots(&host, "1=1");
    host.reserve("origin-a", &kept, 2, false).unwrap();
    assert!(matches!(
        host.reserve("origin-c", &waiting, 2, false).unwrap(),
        Response::Reserved { .. }
    ));
    assert!(matches!(
        host.reserve("origin-d", &reservation("late", vm.clone()), 2, false)
            .unwrap(),
        Response::Full
    ));
    // Dispatched work outlives the pending window and expires only after
    // its origin has been silent for the longer dispatched window.
    host.call(
        "origin-a",
        Request::Dispatched {
            assignment_id: "kept".into(),
        },
    )
    .await
    .unwrap();
    host.db
        .with_connection(|db| {
            let stale =
                i64::try_from(crate::runner::now() - host::PENDING_RESERVATION_MS - 60_000)?;
            db.execute(
                "UPDATE swarm_compute_slots SET renewed_at=?1 WHERE assignment_id='kept'",
                [stale],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        host.reserve("origin-d", &reservation("late", vm.clone()), 2, false)
            .unwrap(),
        Response::Full
    ));
    age_slots(&host, "assignment_id='kept'");
    assert!(matches!(
        host.reserve("origin-d", &reservation("late", vm), 2, false)
            .unwrap(),
        Response::Reserved { .. }
    ));
}

#[tokio::test]
async fn changed_container_definition_is_usable_once_its_old_work_is_released() {
    let f = Fixture::new().await;
    let host = host_fixture(
        &f,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    let mut definition = test_container();
    definition.id = uuid::Uuid::from_u128(77);
    definition.allow_auto_scaling = false;
    let old = Resource::Container {
        definition: definition.clone(),
    };
    definition.image = "registry.example.test/os:next".into();
    let new = Resource::Container { definition };
    host.reserve("origin-a", &reservation("old-work", old), 2, false)
        .unwrap();
    assert!(
        host.reserve("origin-a", &reservation("new-work", new.clone()), 2, false)
            .is_err()
    );
    host.call(
        "origin-a",
        Request::Release {
            assignment_id: "old-work".into(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        host.reserve("origin-a", &reservation("new-work", new), 2, false)
            .unwrap(),
        Response::Reserved { .. }
    ));
}

#[tokio::test]
async fn unresolved_launch_stays_fenced_after_its_reservation_is_released() {
    let f = Fixture::new().await;
    let launcher = Arc::new(CountingLauncher {
        launches: AtomicUsize::new(0),
        fail: true,
    });
    let host = host_fixture(&f, launcher.clone());
    let vm = Resource::Vm {
        id: "vm-unresolved-example".into(),
    };
    let first = reservation("first", vm.clone());
    let runtime_id = reserved(host.reserve("origin-a", &first, 1, false).unwrap());
    let prepare = Request::Prepare {
        runtime_id: runtime_id.clone(),
    };
    let launch = |runtime_id: String| Request::Launch {
        runtime_id,
        bootstrap: Bootstrap {
            endpoint: "ws://example.test/v1/runners/connect".into(),
            enrollment_token: "example-enrollment".into(),
            expires_at_ms: crate::runner::now() + 60_000,
            replacement_instance: None,
        },
    };
    host.call("origin-a", prepare.clone()).await.unwrap();
    assert!(
        host.call("origin-a", launch(runtime_id.clone()))
            .await
            .is_err()
    );
    // While the reservation waits, the ambiguous launch is never repeated.
    assert!(matches!(
        host.call("origin-a", prepare).await.unwrap(),
        Response::Prepared { attempted: true }
    ));
    host.call(
        "origin-a",
        Request::Release {
            assignment_id: "first".into(),
        },
    )
    .await
    .unwrap();
    // An error after startup was attempted does not prove the runner stopped.
    // Releasing its assignment must not authorize another process launch.
    let next = reserved(
        host.reserve("origin-a", &reservation("second", vm), 1, false)
            .unwrap(),
    );
    assert_eq!(next, runtime_id);
    assert!(matches!(
        host.call("origin-a", Request::Prepare { runtime_id: next })
            .await
            .unwrap(),
        Response::Prepared { attempted: true }
    ));
    assert_eq!(launcher.launches.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn repeated_placement_failures_back_off_and_report_setup_problems() {
    let f = Fixture::new().await;
    let allocator = &f.service.allocator;
    let id = "placement-backoff-example";
    assert!(!allocator.deferred(id).unwrap());
    // One lost reply is replayed on the next pass.
    allocator
        .failed(id, &anyhow::anyhow!("synthetic lost reply"))
        .unwrap();
    assert!(!allocator.deferred(id).unwrap());
    assert!(allocator.setup_failure(id).unwrap().is_none());
    // A repeated failure waits, and a setup problem is reported as such.
    allocator
        .failed(id, &anyhow::Error::new(SetupError::Package))
        .unwrap();
    assert!(allocator.deferred(id).unwrap());
    assert_eq!(
        allocator.setup_failure(id).unwrap(),
        Some(SetupError::Package)
    );
    allocator.recovered(id).unwrap();
    assert!(!allocator.deferred(id).unwrap());
    assert!(allocator.setup_failure(id).unwrap().is_none());
    allocator
        .failed(id, &anyhow::Error::new(SetupError::Build))
        .unwrap();
    assert_eq!(
        allocator.setup_failure(id).unwrap(),
        Some(SetupError::Build)
    );
    allocator
        .failed(id, &anyhow::Error::new(SetupError::BuildPythonPackage))
        .unwrap();
    assert_eq!(
        allocator.setup_failure(id).unwrap(),
        Some(SetupError::BuildPythonPackage)
    );
    allocator
        .failed(id, &anyhow::Error::new(SetupError::Manager))
        .unwrap();
    assert_eq!(
        allocator.setup_failure(id).unwrap(),
        Some(SetupError::Manager)
    );
}

/// Delays the first guest preparation, like an image build or VM start.
struct SlowPrepareHosts {
    inner: Arc<dyn allocation::Hosts>,
    slow: std::sync::atomic::AtomicBool,
}

/// Every placement remains slower than the scheduler's bounded wait.
struct AlwaysSlowPrepareHosts {
    inner: Arc<dyn allocation::Hosts>,
}
impl allocation::Hosts for AlwaysSlowPrepareHosts {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Prepare { .. }) {
                tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn completed_slow_placement_is_consumed_without_restarting_setup() {
    let mut f = Fixture::new().await;
    f.service.allocator.hosts = Arc::new(AlwaysSlowPrepareHosts {
        inner: f.service.allocator.hosts.clone(),
    });
    let child = f.child(&f.root, "slow-repeat-example");
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service
            .get("assignment-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Dispatching
    );
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    f.service.tick().await.unwrap();
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_some()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_assignments_enroll_one_runner_for_a_shared_container() {
    let f = Fixture::new().await;
    let first = f.child(&f.root, "first-enrollment-example");
    let second = f.child(&f.root, "second-enrollment-example");
    let first = assignment(&f.root, &first, None, false);
    let second = assignment(&f.root, &second, None, false);
    let selection = f.service.allocator.selection(&first).unwrap();
    let barrier = Arc::new(tokio::sync::Barrier::new(3));
    let spawn = |assignment: Assignment| {
        let allocator = f.service.allocator.clone();
        let selection = selection.clone();
        let barrier = barrier.clone();
        tokio::spawn(async move {
            barrier.wait().await;
            allocator
                .allocate_with_selection(&assignment, &selection)
                .await
        })
    };
    let first = spawn(first);
    let second = spawn(second);
    barrier.wait().await;
    let first = first.await.unwrap().unwrap().unwrap();
    let second = second.await.unwrap().unwrap().unwrap();
    assert_eq!(first, second);
    let count: i64 = f
        .service
        .db
        .with_connection(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM swarm_compute_runners", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(count, 1);
}
impl allocation::Hosts for SlowPrepareHosts {
    fn call<'a>(
        &'a self,
        host: &'a str,
        request: Request,
    ) -> futures_util::future::BoxFuture<'a, Result<Response>> {
        Box::pin(async move {
            if matches!(request, Request::Prepare { .. }) && self.slow.swap(false, Ordering::SeqCst)
            {
                tokio::time::sleep(std::time::Duration::from_millis(900)).await;
            }
            self.inner.call(host, request).await
        })
    }
    fn endpoint(&self, host: &str, resource: &Resource) -> Result<String> {
        self.inner.endpoint(host, resource)
    }
}

#[tokio::test]
async fn slow_guest_setup_continues_in_the_background_and_dispatches_when_ready() {
    let mut f = Fixture::new().await;
    f.service.allocator.hosts = Arc::new(SlowPrepareHosts {
        inner: f.service.allocator.hosts.clone(),
        slow: std::sync::atomic::AtomicBool::new(true),
    });
    let child = f.child(&f.root, "slow-setup-example");
    let started = std::time::Instant::now();
    f.service.tick().await.unwrap();
    // The pass returned while setup was still running, and nothing was
    // dispatched or re-queued in the meantime.
    assert!(started.elapsed() < std::time::Duration::from_millis(800));
    let waiting = f.service.get("assignment-example").unwrap();
    assert_eq!(
        waiting.agent(&child.id).unwrap().status,
        AgentStatus::Dispatching
    );
    assert!(
        f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_none()
    );
    let mut dispatched = false;
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        f.service.tick().await.unwrap();
        if f.service
            .journal
            .observation(&child.assignment_id, crate::runner::now())
            .unwrap()
            .is_some()
        {
            dispatched = true;
            break;
        }
    }
    assert!(dispatched);
    assert_eq!(
        f.assignment(&child.assignment_id).runner_id,
        f.root.runner_id
    );
}

#[tokio::test]
async fn owner_uses_its_own_container_definition_and_refuses_unknown_ones() {
    let f = Fixture::new().await;
    let host = host_fixture(
        &f,
        Arc::new(CountingLauncher {
            launches: AtomicUsize::new(0),
            fail: false,
        }),
    );
    let save = |definition: Container| {
        f.service
            .db
            .edit_compute_inventory(Mutation {
                expected_revision: f.service.db.compute_inventory().unwrap().revision,
                edit: Edit::SaveContainer(definition),
            })
            .unwrap();
    };
    let mut own = test_container();
    own.id = uuid::Uuid::from_u128(201);
    own.host = LOCAL_HOST.into();
    own.max_concurrent_agents = 1;
    own.allow_auto_scaling = false;
    save(own.clone());
    let mut mirror = test_container();
    mirror.id = uuid::Uuid::from_u128(202);
    mirror.host = "server-example".into();
    save(mirror.clone());
    let mut unknown = test_container();
    unknown.id = uuid::Uuid::from_u128(203);
    let reserve = |id: &str, definition: Container| {
        host.call(
            "origin-example",
            Request::Reserve {
                reservation: reservation(id, Resource::Container { definition }),
            },
        )
    };
    // Neither an undefined container nor one this host only refers to runs.
    assert!(reserve("unknown", unknown).await.is_err());
    assert!(reserve("mirror", mirror).await.is_err());
    // The caller's image, Dockerfile and limits are not used.
    let mut claimed = own.clone();
    let source = "FROM example.test/other:1";
    claimed.image = dockerfile_image(claimed.id, source);
    claimed.dockerfile = Some(source.into());
    claimed.max_concurrent_agents = 50;
    claimed.allow_auto_scaling = true;
    let runtime = reserved(reserve("first", claimed.clone()).await.unwrap());
    let recorded: String = f
        .service
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT resource FROM swarm_compute_instances WHERE id=?1",
                [&runtime],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Resource>(&recorded).unwrap(),
        Resource::Container {
            definition: own.clone()
        }
    );
    assert!(matches!(
        reserve("second", claimed.clone()).await.unwrap(),
        Response::Full
    ));
    // Renewal succeeds whichever copy of the definition the caller holds.
    assert_eq!(reserved(reserve("first", own).await.unwrap()), runtime);
    assert_eq!(reserved(reserve("first", claimed).await.unwrap()), runtime);
}
