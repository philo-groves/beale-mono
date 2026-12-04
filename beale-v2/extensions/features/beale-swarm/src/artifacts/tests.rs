use super::*;
struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "beale-artifact-store-example-{}",
            uuid::Uuid::new_v4()
        ));
        let store = Store::open(HostDatabase::open(&root).unwrap()).unwrap();
        Self { root, store }
    }
    fn start(&self, operation: &str) -> Transfer {
        let Started::Transfer(t) = self
            .store
            .start(
                actor(operation),
                PUBLISH,
                json!({"path":"output","name":"Example evidence","description":"Synthetic output"}),
                &self.root,
                1,
            )
            .unwrap()
        else {
            panic!()
        };
        t
    }
    fn rpc(&self, t: &Transfer, command: Command) -> Result<Outcome> {
        self.store.rpc(
            "workspace-example",
            "assignment-example",
            Rpc {
                transfer_id: t.id.clone(),
                command,
            },
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
fn actor(operation: &str) -> Provenance {
    Provenance {
        workspace_id: "workspace-example".into(),
        run_id: "run-example".into(),
        agent_id: "agent-example".into(),
        assignment_id: "assignment-example".into(),
        operation_id: operation.into(),
        task_id: Some("task-example".into()),
        attempt_id: Some("attempt-example".into()),
    }
}
fn entry(path: &str, directory: bool) -> Entry {
    Entry {
        path: path.into(),
        directory,
        size: if directory { 0 } else { 7 },
        sha256: if directory {
            String::new()
        } else {
            "50d858e0985ecc7f60418aaf0cc5ab587f42c2570a884095a9e8ccacd0f6545c".into()
        },
        executable: false,
    }
}
fn manifest(f: &Fixture, t: &Transfer) {
    for (index, e) in [
        entry("", true),
        entry("empty", true),
        entry("example.bin", false),
    ]
    .into_iter()
    .enumerate()
    {
        f.rpc(
            t,
            Command::Entry {
                index: index as u32,
                entry: e,
            },
        )
        .unwrap();
    }
    f.rpc(t, Command::Seal { count: 3 }).unwrap();
}
#[test]
fn interrupted_upload_reopen_lost_ack_and_cross_agent_download() {
    let mut f = Fixture::new();
    let transfer = f.start("publish-example");
    manifest(&f, &transfer);
    f.rpc(
        &transfer,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"exam".to_vec(),
        },
    )
    .unwrap();
    assert!(f.rpc(&transfer, Command::Commit).is_err());
    assert_eq!(
        f.store
            .list(
                "workspace-example",
                Query {
                    cursor: String::new()
                }
            )
            .unwrap()["artifacts"],
        json!([])
    );
    f.store = Store::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert_eq!(f.start("publish-example"), transfer);
    f.rpc(
        &transfer,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"example".to_vec(),
        },
    )
    .unwrap();
    let Outcome::Committed { value, .. } = f.rpc(&transfer, Command::Commit).unwrap() else {
        panic!()
    };
    let Outcome::Committed {
        value: replayed, ..
    } = f.rpc(&transfer, Command::Probe).unwrap()
    else {
        panic!()
    };
    assert_eq!(value, replayed);
    assert_eq!(value["artifact"]["provenance"]["task_id"], "task-example");
    let mut other = actor("download-example");
    other.assignment_id = "assignment-other".into();
    other.agent_id = "agent-other".into();
    let Started::Transfer(download)=f.store.start(other,FETCH,json!({"source":"artifact","reference":value["artifact"]["evidence_ref"],"destination":"shared"}),&f.root,2).unwrap()else{panic!()};
    let Outcome::Reply(Reply::Bytes { bytes, .. }) = f
        .store
        .rpc(
            "workspace-example",
            "assignment-other",
            Rpc {
                transfer_id: download.id.clone(),
                command: Command::Read {
                    index: 2,
                    offset: 0,
                    length: 7,
                },
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(bytes, b"example");
    assert!(
        f.store
            .rpc(
                "workspace-foreign",
                "assignment-other",
                Rpc {
                    transfer_id: download.id.clone(),
                    command: Command::Read {
                        index: 2,
                        offset: 0,
                        length: 7
                    }
                }
            )
            .is_err()
    );
    assert!(f.rpc(&download, Command::Probe).is_err());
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
#[test]
fn manifest_and_chunk_conflicts_do_not_replace_existing_content() {
    let f = Fixture::new();
    let t = f.start("example");
    manifest(&f, &t);
    let mut changed = entry("example.bin", false);
    changed.size = 8;
    assert!(
        f.rpc(
            &t,
            Command::Entry {
                index: 2,
                entry: changed
            }
        )
        .is_err()
    );
    f.rpc(
        &t,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"example".to_vec(),
        },
    )
    .unwrap();
    assert!(
        f.rpc(
            &t,
            Command::Write {
                index: 2,
                offset: 0,
                bytes: b"changed".to_vec()
            }
        )
        .is_err()
    );
    assert!(
        f.store
            .start(
                actor("example"),
                PUBLISH,
                json!({"path":"different","name":"Example","description":""}),
                &f.root,
                1
            )
            .is_err()
    );
    f.rpc(&t, Command::Commit).unwrap();
}
#[test]
fn workspace_snapshot_is_pinned_and_only_selected_content_is_published() {
    let f = Fixture::new();
    let workspace = f.root.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::create_dir(workspace.join("selection")).unwrap();
    std::fs::create_dir(workspace.join("selection/empty")).unwrap();
    std::fs::write(workspace.join("selection/example.bin"), b"example").unwrap();
    std::fs::write(workspace.join("unrelated.txt"), b"unrelated").unwrap();
    let args = json!({"source":"workspace","reference":"selection","destination":"local"});
    let Started::Transfer(t) = f
        .store
        .start(actor("fetch"), FETCH, args.clone(), &workspace, 1)
        .unwrap()
    else {
        panic!()
    };
    std::fs::write(workspace.join("selection/example.bin"), b"changed").unwrap();
    let Started::Transfer(replayed) = f
        .store
        .start(actor("fetch"), FETCH, args, &workspace, 1)
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(t, replayed);
    let Outcome::Reply(Reply::Manifest { entries, .. }) =
        f.rpc(&t, Command::Manifest { offset: 0 }).unwrap()
    else {
        panic!()
    };
    assert_eq!(entries.len(), 3);
    let Outcome::Reply(Reply::Bytes { bytes, .. }) = f
        .rpc(
            &t,
            Command::Read {
                index: 2,
                offset: 0,
                length: 7,
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(bytes, b"example");
    f.rpc(&t, Command::Commit).unwrap();
    let listing = Store::browse(
        &workspace,
        Browse {
            path: String::new(),
            cursor: String::new(),
        },
    )
    .unwrap();
    assert_eq!(listing["entries"].as_array().unwrap().len(), 2);
}
#[test]
fn publication_transaction_rollback_retains_bytes_and_retries_without_duplication() {
    let f = Fixture::new();
    let t = f.start("example");
    manifest(&f, &t);
    f.rpc(
        &t,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"example".to_vec(),
        },
    )
    .unwrap();
    f.store.db.with_connection(|db|{db.execute_batch("CREATE TRIGGER example_fail BEFORE UPDATE OF result ON swarm_artifact_transfers BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;")?;Ok(())}).unwrap();
    assert!(f.rpc(&t, Command::Commit).is_err());
    assert_eq!(
        f.store
            .list(
                "workspace-example",
                Query {
                    cursor: String::new()
                }
            )
            .unwrap()["artifacts"],
        json!([])
    );
    f.store
        .db
        .with_connection(|db| {
            db.execute_batch("DROP TRIGGER example_fail")?;
            Ok(())
        })
        .unwrap();
    f.rpc(&t, Command::Commit).unwrap();
}
#[test]
fn malformed_manifests_and_digest_mismatch_never_publish() {
    let f = Fixture::new();
    let t = f.start("example");
    manifest(&f, &t);
    f.rpc(
        &t,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"changed".to_vec(),
        },
    )
    .unwrap();
    assert!(f.rpc(&t, Command::Commit).is_err());
    let t = f.start("invalid-manifest");
    f.rpc(
        &t,
        Command::Entry {
            index: 0,
            entry: entry("", false),
        },
    )
    .unwrap();
    f.rpc(
        &t,
        Command::Entry {
            index: 1,
            entry: entry("child", false),
        },
    )
    .unwrap();
    assert!(f.rpc(&t, Command::Seal { count: 2 }).is_err());
}

#[test]
fn cancellation_and_stop_during_verification_cannot_publish() {
    let f = Fixture::new();
    let t = f.start("cancel-example");
    manifest(&f, &t);
    f.rpc(
        &t,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"example".to_vec(),
        },
    )
    .unwrap();
    let checks = std::cell::Cell::new(0);
    assert!(
        f.store
            .rpc_checked(
                "workspace-example",
                "assignment-example",
                Rpc {
                    transfer_id: t.id.clone(),
                    command: Command::Commit
                },
                &|| {
                    checks.set(checks.get() + 1);
                    ensure!(checks.get() < 2, "synthetic lease loss");
                    Ok(())
                }
            )
            .is_err()
    );
    let Outcome::Committed { value, .. } = f.rpc(&t, Command::Cancel).unwrap() else {
        panic!()
    };
    assert_eq!(value["cancelled"], true);
    let Outcome::Committed { value, .. } = f.rpc(&t, Command::Commit).unwrap() else {
        panic!()
    };
    assert_eq!(value["cancelled"], true);
    assert_eq!(
        f.store
            .list(
                "workspace-example",
                Query {
                    cursor: String::new()
                }
            )
            .unwrap()["artifacts"],
        json!([])
    );
}
#[test]
fn declared_content_beyond_the_assignment_or_workspace_limit_fails_the_transfer() {
    let mut f = Fixture::new();
    f.store.limits = (10, 100);
    let first = f.start("first");
    manifest(&f, &first);
    let second = f.start("second");
    for (index, e) in [entry("", true), entry("example.bin", false)]
        .into_iter()
        .enumerate()
    {
        let outcome = f
            .rpc(
                &second,
                Command::Entry {
                    index: index as u32,
                    entry: e,
                },
            )
            .unwrap();
        if index == 1 {
            let Outcome::Committed { value, .. } = outcome else {
                panic!("unfinished transfers above the assignment limit must fail")
            };
            assert_eq!(value["failed"], true);
        }
    }
    // The failure is terminal and replayed; nothing more is admitted.
    assert!(matches!(
        f.rpc(&second, Command::Probe).unwrap(),
        Outcome::Committed { .. }
    ));
    f.rpc(
        &first,
        Command::Write {
            index: 2,
            offset: 0,
            bytes: b"example".to_vec(),
        },
    )
    .unwrap();
    f.rpc(&first, Command::Commit).unwrap();
    // A finished publication no longer counts against its assignment.
    let third = f.start("third");
    manifest(&f, &third);
    f.store.limits = (10, 14);
    let fourth = f.start("fourth");
    f.rpc(
        &fourth,
        Command::Entry {
            index: 0,
            entry: entry("", true),
        },
    )
    .unwrap();
    assert!(matches!(
        f.rpc(
            &fourth,
            Command::Entry {
                index: 1,
                entry: entry("example.bin", false),
            },
        )
        .unwrap(),
        Outcome::Committed { .. }
    ));
    let stored: i64 = f
        .store
        .db
        .with_connection(|db| {
            Ok(db.query_row(
                "SELECT sum(bytes) FROM swarm_artifact_usage WHERE workspace_id='workspace-example'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stored, 14);
}
