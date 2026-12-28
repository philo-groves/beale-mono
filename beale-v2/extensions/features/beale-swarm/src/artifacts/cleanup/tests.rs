use super::*;
struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "beale-artifact-cleanup-example-{}",
            uuid::Uuid::new_v4()
        ));
        let store = Store::open(HostDatabase::open(&root).unwrap()).unwrap();
        Self { root, store }
    }
    fn actor(operation: &str) -> Provenance {
        Provenance {
            workspace_id: "workspace-example".into(),
            run_id: "run-example".into(),
            agent_id: "agent-example".into(),
            assignment_id: "assignment-example".into(),
            operation_id: operation.into(),
            task_id: None,
            attempt_id: None,
        }
    }
    fn start(&self, operation: &str) -> Transfer {
        let Started::Transfer(t) = self
            .store
            .start(
                Self::actor(operation),
                PUBLISH,
                json!({"path":"example.bin","name":"Example","description":""}),
                &self.root,
                1,
            )
            .unwrap()
        else {
            panic!()
        };
        t
    }
    fn rpc(&self, t: &Transfer, command: Command) -> Outcome {
        self.store
            .rpc(
                "workspace-example",
                "assignment-example",
                Rpc {
                    transfer_id: t.id.clone(),
                    command,
                },
            )
            .unwrap()
    }
    fn partial(&self, t: &Transfer) {
        self.rpc(
            t,
            Command::Entry {
                index: 0,
                entry: Entry {
                    path: String::new(),
                    directory: false,
                    size: 7,
                    sha256: "50d858e0985ecc7f60418aaf0cc5ab587f42c2570a884095a9e8ccacd0f6545c"
                        .into(),
                    executable: false,
                },
            },
        );
        self.rpc(t, Command::Seal { count: 1 });
        self.rpc(
            t,
            Command::Write {
                index: 0,
                offset: 0,
                bytes: b"exam".to_vec(),
            },
        );
    }
    fn cleanup(&self, abandoned: bool) -> CleanupBatch {
        self.store.cleanup(None, |_, _, _| Ok(abandoned)).unwrap()
    }
    fn directory(&self, t: &Transfer) -> PathBuf {
        self.store.root.join(&t.id)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn cancelled_bytes_are_removed_but_lost_ack_receipt_and_identity_survive() {
    let f = Fixture::new();
    let t = f.start("cancel-example");
    f.partial(&t);
    let Outcome::Committed {
        value: original, ..
    } = f.rpc(&t, Command::Cancel)
    else {
        panic!()
    };
    assert_eq!(f.cleanup(false).reclaimed, 1);
    assert!(!f.directory(&t).exists());
    let Outcome::Committed { value, .. } = f.rpc(&t, Command::Commit) else {
        panic!()
    };
    assert_eq!(value, original);
    let Started::Result(value) = f
        .store
        .start(
            Fixture::actor("cancel-example"),
            PUBLISH,
            json!({"path":"example.bin","name":"Example","description":""}),
            &f.root,
            999,
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(value, original);
    assert!(!f.directory(&t).exists());
    assert!(f.store.spool(&t.id).is_err());
    assert_eq!(f.cleanup(true).reclaimed, 0);
}

#[test]
fn pending_transfers_remain_recoverable_regardless_of_age_and_missing_ownership() {
    let f = Fixture::new();
    let t = f.start("pending-example");
    f.partial(&t);
    assert_eq!(f.cleanup(false).reclaimed, 0);
    let reopened = Store::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert_eq!(
        reopened
            .cleanup(None, |_, _, _| Ok(false))
            .unwrap()
            .reclaimed,
        0
    );
    assert!(matches!(
        f.rpc(&t, Command::Status { index: 0 }),
        Outcome::Reply(Reply::Status { received: 4 })
    ));
    f.rpc(
        &t,
        Command::Write {
            index: 0,
            offset: 4,
            bytes: b"ple".to_vec(),
        },
    );
    f.rpc(&t, Command::Commit);
    assert_eq!(f.cleanup(true).reclaimed, 0);
    assert_eq!(
        std::fs::read(f.directory(&t).join("0.data")).unwrap(),
        b"example"
    );
}

#[test]
fn published_sources_survive_terminal_owners_and_download_cleanup() {
    let f = Fixture::new();
    let t = f.start("publish-example");
    f.partial(&t);
    f.rpc(
        &t,
        Command::Write {
            index: 0,
            offset: 4,
            bytes: b"ple".to_vec(),
        },
    );
    f.rpc(&t, Command::Commit);
    let Started::Transfer(download) = f
        .store
        .start(
            Fixture::actor("fetch-example"),
            FETCH,
            json!({"source":"artifact","reference":t.id,"destination":"shared"}),
            &f.root,
            2,
        )
        .unwrap()
    else {
        panic!()
    };
    let Outcome::Committed { value: receipt, .. } = f.rpc(&download, Command::Commit) else {
        panic!()
    };
    // A leftover transfer-local file must not cause the referenced source to be removed.
    let own = f.store.spool(&download.id).unwrap();
    std::fs::write(own.join("stale.part"), b"temporary").unwrap();
    assert_eq!(f.cleanup(true).reclaimed, 1);
    assert!(!own.exists());
    assert!(f.directory(&t).exists());
    let Outcome::Committed { value, .. } = f.rpc(&download, Command::Probe) else {
        panic!()
    };
    assert_eq!(value, receipt);
    let Started::Transfer(next) = f
        .store
        .start(
            Fixture::actor("second-fetch"),
            FETCH,
            json!({"source":"artifact","reference":t.id,"destination":"shared-again"}),
            &f.root,
            3,
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(
        matches!(f.rpc(&next,Command::Read{index:0,offset:0,length:7}),Outcome::Reply(Reply::Bytes{bytes,..}) if bytes==b"example")
    );
}

#[test]
fn tombstone_and_deletion_recover_after_interruptions_without_recapturing_source() {
    let f = Fixture::new();
    let source = f.root.join("source");
    std::fs::write(&source, b"example").unwrap();
    let args = json!({"source":"workspace","reference":"source","destination":"local"});
    let Started::Transfer(t) = f
        .store
        .start(Fixture::actor("snapshot"), FETCH, args.clone(), &f.root, 1)
        .unwrap()
    else {
        panic!()
    };
    // Crash after the durable mark, before filesystem deletion.
    assert!(f.store.mark_abandoned(&t.id, &|_, _, _| Ok(true)).unwrap());
    std::fs::remove_file(source).unwrap();
    let reopened = Store::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert!(matches!(
        reopened
            .start(Fixture::actor("snapshot"), FETCH, args, &f.root, 2)
            .unwrap(),
        Started::Result(_)
    ));
    assert!(f.directory(&t).exists());
    // Crash after physical deletion, before the reclaimed marker commits.
    f.store.db.with_connection(|db| {db.execute_batch("CREATE TRIGGER example_cleanup_failure BEFORE UPDATE OF reclaimed ON swarm_artifact_cleanup BEGIN SELECT RAISE(ABORT,'synthetic interruption'); END;")?;Ok(())}).unwrap();
    assert_eq!(f.cleanup(false).failures, 1);
    assert!(!f.directory(&t).exists());
    f.store
        .db
        .with_connection(|db| {
            db.execute_batch("DROP TRIGGER example_cleanup_failure")?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        reopened
            .cleanup(None, |_, _, _| Ok(false))
            .unwrap()
            .reclaimed,
        1
    );
    assert_eq!(
        f.store
            .db
            .with_connection(|db| Ok(db.query_row(
                "SELECT count(*) FROM swarm_artifact_entries WHERE transfer_id=?1",
                [&t.id],
                |r| r.get::<_, u32>(0)
            )?))
            .unwrap(),
        0
    );
}

#[test]
fn active_io_is_skipped_and_other_store_instances_cannot_race_reclamation() {
    let f = Fixture::new();
    let t = f.start("busy-example");
    f.partial(&t);
    let lock = f.store.transfer_lock(&t.id, true).unwrap().unwrap();
    let other = Store::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert_eq!(
        other.cleanup(None, |_, _, _| Ok(true)).unwrap().reclaimed,
        0
    );
    assert!(f.directory(&t).exists());
    drop(lock);
    assert_eq!(
        other.cleanup(None, |_, _, _| Ok(true)).unwrap().reclaimed,
        1
    );
    assert!(matches!(
        f.rpc(
            &t,
            Command::Write {
                index: 0,
                offset: 4,
                bytes: b"ple".to_vec()
            }
        ),
        Outcome::Committed { .. }
    ));
    assert!(!f.directory(&t).exists());
}

#[test]
fn pages_make_progress_past_recoverable_transfers_and_unknown_directories_are_untouched() {
    let f = Fixture::new();
    let unknown = f.store.root.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&unknown).unwrap();
    std::fs::write(unknown.join("example"), b"keep").unwrap();
    for index in 0..BATCH_SIZE + 3 {
        f.start(&format!("page-{index}"));
    }
    let first = f.store.cleanup(None, |_, _, _| Ok(false)).unwrap();
    assert!(first.next.is_some());
    let last = f
        .store
        .cleanup(first.next.as_deref(), |_, _, _| Ok(true))
        .unwrap();
    assert_eq!(last.reclaimed, 3);
    assert!(last.next.is_none());
    assert!(unknown.join("example").exists());
}

#[test]
fn cleanup_never_follows_a_transfer_directory_link() {
    let f = Fixture::new();
    let t = f.start("link-example");
    f.rpc(&t, Command::Cancel);
    let outside = f.root.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("sentinel"), b"keep").unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(f.directory(&t))
            .arg(&outside)
            .output()
            .unwrap()
            .status
            .success()
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, f.directory(&t)).unwrap();
    assert_eq!(f.cleanup(true).failures, 1);
    assert_eq!(std::fs::read(outside.join("sentinel")).unwrap(), b"keep");
    #[cfg(windows)]
    std::fs::remove_dir(f.directory(&t)).unwrap();
    #[cfg(unix)]
    std::fs::remove_file(f.directory(&t)).unwrap();
    assert_eq!(f.cleanup(false).reclaimed, 1);
    assert!(outside.join("sentinel").exists());
}

#[test]
fn schema_eleven_upgrade_preserves_publications_and_resumable_uploads() {
    let f = Fixture::new();
    let published = f.start("published-upgrade");
    f.partial(&published);
    f.rpc(
        &published,
        Command::Write {
            index: 0,
            offset: 4,
            bytes: b"ple".to_vec(),
        },
    );
    f.rpc(&published, Command::Commit);
    let pending = f.start("pending-upgrade");
    f.partial(&pending);
    // Remove the later board schema so its column migrations can run again.
    f.store.db.with_connection(|db|{db.execute_batch("DROP TABLE swarm_artifact_cleanup; DROP INDEX swarm_artifact_catalog_transfer; DROP INDEX swarm_artifact_sources; DROP TABLE swarm_board_messages; UPDATE schema_versions SET version=11 WHERE owner='beale-swarm';")?;Ok(())}).unwrap();
    let reopened = Store::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert_eq!(
        reopened.db.schema_version(crate::FEATURE_ID).unwrap(),
        crate::store::MIGRATIONS.len() as i64
    );
    assert_eq!(
        reopened
            .cleanup(None, |_, _, _| Ok(false))
            .unwrap()
            .reclaimed,
        0
    );
    assert!(f.directory(&published).exists());
    assert!(f.directory(&pending).exists());
    assert!(matches!(
        f.rpc(&pending, Command::Status { index: 0 }),
        Outcome::Reply(Reply::Status { received: 4 })
    ));
    assert_eq!(
        f.store
            .list(
                "workspace-example",
                Query {
                    cursor: String::new()
                }
            )
            .unwrap()["artifacts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
