use super::*;
use crate::swarm::host::{Host, Launcher};
use beale_contracts::{
    compute::{Container, ContainerEngine},
    runner::{Bootstrap, Purpose},
    swarm_compute::{Reservation, Response},
};
use futures_util::future::BoxFuture;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

struct Probe {
    usage: AtomicU64,
    calls: AtomicUsize,
    startup: AtomicU64,
    host_total: AtomicU64,
    host_available: AtomicU64,
}
impl Launcher for Probe {
    fn host_memory(&self, _root: &std::path::Path) -> (u64, u64) {
        (
            self.host_total.load(Ordering::SeqCst),
            self.host_available.load(Ordering::SeqCst),
        )
    }
    fn prepare<'a>(&'a self, _id: &'a str, _r: &'a Resource) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn launch<'a>(
        &'a self,
        _id: &'a str,
        _r: &'a Resource,
        _b: Bootstrap,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn memory<'a>(
        &'a self,
        _id: &'a str,
        _r: &'a Resource,
    ) -> BoxFuture<'a, Result<Option<Usage>>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let bytes = self.usage.load(Ordering::SeqCst);
            Ok(
                (bytes > 0 || self.startup.load(Ordering::SeqCst) > 0).then_some(Usage {
                    resident_bytes: bytes,
                    startup_bytes: self.startup.load(Ordering::SeqCst),
                }),
            )
        })
    }
}
struct Fixture {
    host: Host,
    probe: Arc<Probe>,
    path: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("beale-memory-example-{}", uuid::Uuid::new_v4()));
        let db = HostDatabase::open(&path).unwrap();
        migrate(&db).unwrap();
        let probe = Arc::new(Probe {
            usage: AtomicU64::new(4 * GIB),
            calls: AtomicUsize::new(0),
            startup: AtomicU64::new(0),
            host_total: AtomicU64::new(10 * GIB),
            host_available: AtomicU64::new(6 * GIB),
        });
        Self {
            host: Host {
                db,
                root: path.clone(),
                launcher: probe.clone(),
                effects: Default::default(),
                memory_poll: Arc::new(tokio::sync::Mutex::new(())),
            },
            probe,
            path,
        }
    }
    fn request(id: &str) -> Reservation {
        Reservation {
            assignment_id: id.into(),
            workspace_id: "workspace-example".into(),
            purpose: Purpose::Discovery,
            resource: Resource::Vm {
                id: "vm-example".into(),
            },
        }
    }
    fn container() -> Resource {
        Resource::Container {
            definition: Container {
                id: uuid::Uuid::from_u128(42),
                name: "Example container".into(),
                engine: ContainerEngine::Docker,
                host: "local".into(),
                hosts: Vec::new(),
                image: "example.test/container:1".into(),
                dockerfile: None,
                allow_auto_scaling: true,
                max_concurrent_agents: 8,
            },
        }
    }
    fn budget() -> Budget {
        Budget {
            available: 8 * GIB,
            headroom: GIB,
            worker: 4 * GIB,
        }
    }
}

#[tokio::test]
async fn cold_vm_startup_and_host_headroom_override_a_small_average() {
    let f = Fixture::new();
    f.probe.usage.store(0, Ordering::SeqCst);
    f.probe.startup.store(8 * GIB, Ordering::SeqCst);
    let budget = f
        .host
        .memory_budget(&Fixture::request("cold").resource)
        .await
        .unwrap();
    assert_eq!(budget.worker, 8 * GIB);
    assert_eq!(budget.headroom, GIB / 2);
    assert!(!budget.fits(0));
}

#[tokio::test]
async fn cold_container_uses_smaller_reserve_then_learns_container_usage_only() {
    let f = Fixture::new();
    let container = Fixture::container();
    let mut other_container = Fixture::container();
    if let Resource::Container { definition } = &mut other_container {
        definition.id = uuid::Uuid::from_u128(43);
    }
    let budget = f.host.memory_budget(&container).await.unwrap();
    assert_eq!(budget.worker, CONTAINER_COLD_BYTES);
    assert_eq!(budget.headroom, HOST_MIN_HEADROOM_BYTES);
    let now = crate::runner::now();
    f.host.db.with_connection(|db| {
        db.execute(
            "INSERT INTO swarm_compute_memory_samples(at_ms,bytes,workers,kind,resource_key) VALUES(?1,?2,1,'container',?3)",
            params![i64::try_from(now)?, i64::try_from(384 * MIB)?, container.key()],
        )?;
        db.execute(
            "INSERT INTO swarm_compute_memory_samples(at_ms,bytes,workers,kind,resource_key) VALUES(?1,?2,1,'vm',?3)",
            params![i64::try_from(now)?, i64::try_from(4 * GIB)?, Fixture::request("vm").resource.key()],
        )?;
        db.execute(
            "INSERT INTO swarm_compute_memory_samples(at_ms,bytes,workers,kind,resource_key) VALUES(?1,?2,1,'container',?3)",
            params![i64::try_from(now)?, i64::try_from(4 * GIB)?, other_container.key()],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, now, &container))
            .unwrap(),
        480 * MIB
    );
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, now, &other_container))
            .unwrap(),
        5 * GIB
    );
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, now, &Fixture::request("vm").resource))
            .unwrap(),
        5 * GIB
    );
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(
                db,
                now,
                &Resource::Vm {
                    id: "other-vm".into()
                }
            ))
            .unwrap(),
        GIB + GIB / 4
    );
}

#[tokio::test]
async fn large_host_headroom_is_two_percent_instead_of_ten() {
    let f = Fixture::new();
    f.probe.host_total.store(32 * GIB, Ordering::SeqCst);
    f.probe.host_available.store(11 * GIB / 2, Ordering::SeqCst);
    let budget = f.host.memory_budget(&Fixture::container()).await.unwrap();
    assert_eq!(budget.headroom, 32 * GIB / 50);
    assert_eq!(budget.worker, CONTAINER_COLD_BYTES);
    assert!(budget.fits(5 * GIB / 2));
}

#[test]
fn simultaneous_reservations_share_one_ram_budget() {
    let f = Fixture::new();
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let jobs = (0..2)
        .map(|i| {
            let host = f.host.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                host.reserve_budget(
                    "origin-example",
                    &Fixture::request(&format!("worker-{i}")),
                    10,
                    false,
                    Fixture::budget(),
                )
                .unwrap()
            })
        })
        .collect::<Vec<_>>();
    let responses = jobs
        .into_iter()
        .map(|j| j.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        responses
            .iter()
            .filter(|r| matches!(r, Response::Reserved { .. }))
            .count(),
        1
    );
    assert_eq!(
        responses
            .iter()
            .filter(|r| matches!(r, Response::MemoryPressure))
            .count(),
        1
    );
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn ram_admission_is_atomic_even_with_concurrency_room_and_replays_are_not_recharged() {
    let f = Fixture::new();
    let first = Fixture::request("first");
    assert!(matches!(
        f.host
            .reserve_budget("origin-a", &first, 10, false, Fixture::budget())
            .unwrap(),
        Response::Reserved { .. }
    ));
    assert!(matches!(
        f.host
            .reserve_budget(
                "origin-b",
                &Fixture::request("second"),
                10,
                false,
                Fixture::budget()
            )
            .unwrap(),
        Response::MemoryPressure
    ));
    assert!(matches!(
        f.host
            .reserve_budget(
                "origin-a",
                &first,
                10,
                false,
                Budget {
                    available: 0,
                    ..Fixture::budget()
                }
            )
            .unwrap(),
        Response::Reserved { .. }
    ));
    let count: i64 = f
        .host
        .db
        .with_connection(|db| {
            Ok(db.query_row("SELECT count(*) FROM swarm_compute_slots", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn poll_deduplicates_shared_guests_and_averages_per_settled_worker() {
    let f = Fixture::new();
    let budget = Budget {
        available: 64 * GIB,
        ..Fixture::budget()
    };
    for (owner, id) in [("origin-a", "a"), ("origin-b", "b")] {
        f.host
            .reserve_budget(owner, &Fixture::request(id), 10, false, budget)
            .unwrap();
    }
    f.host
        .db
        .with_connection(|db| {
            db.execute("UPDATE swarm_compute_slots SET dispatched_at=100000", [])?;
            Ok(())
        })
        .unwrap();
    f.host.poll_memory_at(110_000).await.unwrap();
    assert_eq!(f.probe.calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        f.host.db.with_connection(|db| pending(db)).unwrap(),
        8 * GIB
    );
    f.host.poll_memory_at(140_000).await.unwrap();
    assert_eq!(f.probe.calls.load(Ordering::SeqCst), 1);
    assert_eq!(f.host.db.with_connection(|db| pending(db)).unwrap(), 0);
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, 140_000, &Fixture::request("a").resource))
            .unwrap(),
        (5 * GIB) / 2
    );
    f.probe.usage.store(8 * GIB, Ordering::SeqCst);
    f.host.poll_memory_at(141_000).await.unwrap();
    assert_eq!(f.probe.calls.load(Ordering::SeqCst), 1);
    f.host.poll_memory_at(150_000).await.unwrap();
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, 150_000, &Fixture::request("a").resource))
            .unwrap(),
        (15 * GIB) / 4
    );
    // Old samples cannot make a cold host appear cheap after a long outage.
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, 500_001, &Fixture::request("a").resource))
            .unwrap(),
        5 * GIB / 4
    );
}

#[tokio::test]
async fn unavailable_samples_keep_pending_ram_and_do_not_learn_zero_size() {
    let f = Fixture::new();
    f.probe.usage.store(0, Ordering::SeqCst);
    f.host
        .reserve_budget(
            "origin-a",
            &Fixture::request("pending"),
            10,
            false,
            Fixture::budget(),
        )
        .unwrap();
    f.host
        .db
        .with_connection(|db| {
            db.execute("UPDATE swarm_compute_slots SET dispatched_at=1", [])?;
            Ok(())
        })
        .unwrap();
    f.host.poll_memory_at(100_000).await.unwrap();
    assert_eq!(
        f.host.db.with_connection(|db| pending(db)).unwrap(),
        4 * GIB
    );
    assert_eq!(
        f.host
            .db
            .with_connection(|db| estimate(db, 100_000, &Fixture::request("a").resource))
            .unwrap(),
        5 * GIB / 4
    );
}

#[test]
fn engine_memory_units_are_checked_and_never_use_the_limit_as_usage() {
    use crate::swarm::launch::memory_bytes;
    assert_eq!(memory_bytes("1.5GiB / 32GiB"), Some(3 * GIB / 2));
    assert_eq!(memory_bytes("256 MB / 1 GB"), Some(256_000_000));
    assert_eq!(memory_bytes("0B / 8GiB"), Some(0));
    for value in [
        "-- / --",
        "NaNMiB",
        "-1GiB",
        "1.2.3MiB",
        "999999999999999999999999999999999999999999TiB",
    ] {
        assert_eq!(memory_bytes(value), None);
    }
}

#[test]
fn schema_two_preserves_old_slots_and_budgets_them_until_observed() {
    let path = std::env::temp_dir().join(format!(
        "beale-memory-upgrade-example-{}",
        uuid::Uuid::new_v4()
    ));
    {
        let db = HostDatabase::open(&path).unwrap();
        db.migrate_schema("swarm-compute", &[crate::swarm::allocation::MIGRATION])
            .unwrap();
        db.with_connection(|c|{c.execute("INSERT INTO swarm_compute_slots VALUES('origin-example','assignment-example','runtime-example','{}',0)",[])?;Ok(())}).unwrap();
        migrate(&db).unwrap();
        migrate(&db).unwrap();
        assert_eq!(db.schema_version("swarm-compute").unwrap(), 8);
        assert_eq!(db.with_connection(|c| pending(c)).unwrap(), GIB);
    }
    std::fs::remove_dir_all(path).unwrap();
}
