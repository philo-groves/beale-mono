use super::*;
use beale_contracts::plugins::{ResourceFile, ResourceManifest};
use beale_extender::{PluginResource, PluginSnapshot};

fn blob(bytes: &[u8]) -> Blob {
    Blob {
        sha256: journal::digest(bytes),
        size: bytes.len() as u64,
    }
}
fn upload(f: &Fixture, id: &str, blob: &Blob, offset: u64, bytes: &[u8]) -> Request {
    Request::WriteBlob(Operation {
        context: f.context(id),
        payload: BlobChunk {
            blob: blob.clone(),
            offset,
            bytes: bytes.into(),
        },
    })
}
fn read(f: &Fixture, blob: &Blob) -> Request {
    Request::ReadBlob(Operation {
        context: f.context("read-example"),
        payload: BlobRange {
            blob: blob.clone(),
            offset: 0,
            length: blob.size.min(MAX_BLOB_CHUNK_BYTES as u64) as u32,
        },
    })
}
fn publication(f: &Fixture, id: &str, blob: &Blob, revision: &str, path: &str) -> Request {
    Request::PublishArtifact(Operation {
        context: f.context(id),
        payload: ArtifactCandidate {
            blob: blob.clone(),
            workspace_revision: revision.into(),
            path: path.into(),
            media_type: "text/plain".into(),
            producing_operation_id: "tool-example".into(),
        },
    })
}
fn code(response: Response, expected: ErrorCode) {
    assert!(
        matches!(response, Response::Error {code, ..} if code == expected),
        "{response:?}"
    );
}
fn staged(f: &mut Fixture, plugins: &[PluginSnapshot]) -> WorkspaceSnapshot {
    let source = f.root.join("source");
    std::fs::create_dir_all(source.join("src")).unwrap();
    std::fs::write(source.join("src/example.txt"), b"example source").unwrap();
    std::fs::write(source.join("excluded.txt"), b"not selected").unwrap();
    let snapshot = f
        .proxy
        .journal
        .stage_directory(
            &f.assignment.workspace_id,
            &source,
            &["src/example.txt".into()],
            plugins,
            None,
        )
        .unwrap();
    f.assignment.lease.assignment_id = Uuid::new_v4().to_string();
    f.assignment.workspace_revision = snapshot.revision.clone();
    f.assignment.files = snapshot.files.clone();
    f.assignment.plugins = snapshot.plugins.clone();
    f.proxy.journal.assign(&f.assignment, &profile()).unwrap();
    snapshot
}
fn restart(f: &mut Fixture) {
    f.proxy = Proxy::new(HostDatabase::open(&f.root).unwrap(), f.backend.clone()).unwrap();
    let (principal, token) = f.proxy.journal.connect(&f.reconnect, now()).unwrap();
    f.principal = principal;
    f.reconnect = token;
    f.proxy.journal.hello(&f.principal, &hello()).unwrap();
}

#[tokio::test]
async fn staged_files_and_portable_plugins_are_immutable_and_assignment_scoped() {
    let mut f = Fixture::new(FakeBackend::default());
    let bytes = b"# Example plugin";
    let file = ResourceFile {
        path: "PLUGIN.md".into(),
        sha256: journal::digest(bytes),
        size: bytes.len() as u64,
        executable: false,
    };
    let plugin = PluginSnapshot {
        manifest: ResourceManifest {
            plugin: "example-plugin".into(),
            has_tools: true,
            files: vec![file.clone()],
        },
        resources: vec![PluginResource {
            file,
            bytes: bytes.to_vec(),
        }],
    };
    let snapshot = staged(&mut f, &[plugin]);
    assert_eq!(snapshot.files.len(), 1);
    std::fs::write(f.root.join("source/src/example.txt"), b"changed source").unwrap();
    assert!(
        matches!(f.call(read(&f, &snapshot.files[0].blob)).await, Response::Blob(BlobChunk {bytes, ..}) if bytes == b"example source")
    );
    assert!(
        matches!(f.call(read(&f, &blob(bytes))).await, Response::Blob(BlobChunk {bytes: value, ..}) if value == bytes)
    );
    let mut foreign = f.assignment.clone();
    foreign.lease.assignment_id = Uuid::new_v4().to_string();
    foreign.workspace_id = "workspace-other".into();
    assert!(f.proxy.journal.assign(&foreign, &profile()).is_err());
    foreign.files.clear();
    foreign.plugins.clear();
    f.proxy.journal.assign(&foreign, &profile()).unwrap();
    f.assignment = foreign;
    code(
        f.call(read(&f, &snapshot.files[0].blob)).await,
        ErrorCode::Invalid,
    );
    code(f.call(read(&f, &blob(bytes))).await, ErrorCode::Invalid);
    f.cleanup();
}

#[tokio::test]
async fn interrupted_upload_resumes_and_duplicate_chunks_do_not_repeat_effects() {
    let mut f = Fixture::new(FakeBackend::default());
    let bytes = vec![b'x'; MAX_BLOB_CHUNK_BYTES + 13];
    let descriptor = blob(&bytes);
    let first = upload(
        &f,
        "chunk-one",
        &descriptor,
        0,
        &bytes[..MAX_BLOB_CHUNK_BYTES],
    );
    let receipt = f.call(first.clone()).await;
    assert!(matches!(
        receipt,
        Response::BlobStored {
            complete: false,
            received_bytes: 65536,
            ..
        }
    ));
    code(f.call(read(&f, &descriptor)).await, ErrorCode::Invalid);
    restart(&mut f);
    assert_eq!(f.call(first).await, receipt);
    assert_eq!(
        f.call(upload(
            &f,
            "duplicate-chunk",
            &descriptor,
            0,
            &bytes[..MAX_BLOB_CHUNK_BYTES]
        ))
        .await,
        receipt
    );
    let mut bad = bytes[..MAX_BLOB_CHUNK_BYTES].to_vec();
    bad[0] = b'z';
    code(
        f.call(upload(&f, "changed-chunk", &descriptor, 0, &bad))
            .await,
        ErrorCode::OperationConflict,
    );
    assert!(matches!(
        f.call(upload(
            &f,
            "chunk-two",
            &descriptor,
            MAX_BLOB_CHUNK_BYTES as u64,
            &bytes[MAX_BLOB_CHUNK_BYTES..]
        ))
        .await,
        Response::BlobStored { complete: true, .. }
    ));
    restart(&mut f);
    assert!(
        matches!(f.call(read(&f, &descriptor)).await, Response::Blob(BlobChunk {bytes, ..}) if bytes.len() == MAX_BLOB_CHUNK_BYTES)
    );
    // Reusing an operation ID with different content remains a conflict.
    code(
        f.call(upload(&f, "chunk-one", &descriptor, 0, &bad)).await,
        ErrorCode::OperationConflict,
    );
    f.cleanup();
}

#[tokio::test]
async fn digest_failures_roll_back_final_chunk_and_empty_blobs_round_trip() {
    let f = Fixture::new(FakeBackend::default());
    let bytes = vec![b'a'; MAX_BLOB_CHUNK_BYTES + 1];
    let descriptor = blob(&bytes);
    f.call(upload(
        &f,
        "first",
        &descriptor,
        0,
        &bytes[..MAX_BLOB_CHUNK_BYTES],
    ))
    .await;
    code(
        f.call(upload(
            &f,
            "last",
            &descriptor,
            MAX_BLOB_CHUNK_BYTES as u64,
            b"b",
        ))
        .await,
        ErrorCode::Invalid,
    );
    code(f.call(read(&f, &descriptor)).await, ErrorCode::Invalid);
    assert!(matches!(
        f.call(upload(
            &f,
            "last",
            &descriptor,
            MAX_BLOB_CHUNK_BYTES as u64,
            b"a"
        ))
        .await,
        Response::BlobStored { complete: true, .. }
    ));
    let empty = blob(b"");
    assert!(matches!(
        f.call(upload(&f, "empty", &empty, 0, b"")).await,
        Response::BlobStored {
            complete: true,
            received_bytes: 0,
            ..
        }
    ));
    assert!(
        matches!(f.call(read(&f, &empty)).await, Response::Blob(BlobChunk {bytes, ..}) if bytes.is_empty())
    );
    f.cleanup();
}

#[tokio::test]
async fn publication_commits_evidence_once_and_conflicts_keep_candidates() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let snapshot = staged(&mut f, &[]);
    let descriptor = blob(b"example artifact");
    f.call(upload(&f, "candidate", &descriptor, 0, b"example artifact"))
        .await;
    let request = publication(
        &f,
        "publish-example",
        &descriptor,
        &snapshot.revision,
        "results/example.txt",
    );
    code(f.call(request.clone()).await, ErrorCode::OperationConflict);
    f.call(f.tool()).await;
    let receipt = f.call(request.clone()).await;
    let Response::ArtifactAccepted {
        evidence_ref,
        workspace_revision,
        ..
    } = &receipt
    else {
        panic!("{receipt:?}")
    };
    let artifact = f
        .proxy
        .journal
        .published_artifact(&f.assignment.workspace_id, evidence_ref)
        .unwrap();
    assert_eq!(artifact.session_id, f.assignment.session_id);
    assert_eq!(artifact.producing_operation_id, "tool-example");
    assert_eq!(
        f.proxy
            .journal
            .artifact_bytes(&f.assignment.workspace_id, evidence_ref)
            .unwrap(),
        b"example artifact"
    );
    assert!(
        f.proxy
            .journal
            .published_artifact("workspace-other", evidence_ref)
            .is_err()
    );
    assert!(!f.root.join("source/results/example.txt").exists());
    restart(&mut f);
    assert_eq!(f.call(request).await, receipt);
    code(
        f.call(publication(
            &f,
            "conflict",
            &descriptor,
            &snapshot.revision,
            "results/second.txt",
        ))
        .await,
        ErrorCode::RevisionConflict,
    );
    assert!(matches!(
        f.call(read(&f, &descriptor)).await,
        Response::Blob(_)
    ));
    assert!(matches!(
        f.call(publication(
            &f,
            "rebased",
            &descriptor,
            workspace_revision,
            "results/second.txt"
        ))
        .await,
        Response::ArtifactAccepted { .. }
    ));
    f.cleanup();
}

#[tokio::test]
async fn publication_failure_before_receipt_rolls_back_content_revision_and_intent() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let snapshot = staged(&mut f, &[]);
    let descriptor = blob(b"example artifact");
    f.call(upload(&f, "candidate", &descriptor, 0, b"example artifact"))
        .await;
    f.call(f.tool()).await;
    f.proxy.journal.db.with_connection(|db| {
        db.execute_batch("CREATE TRIGGER interrupt_publication BEFORE UPDATE OF response ON runner_operations WHEN NEW.kind='publish_artifact' BEGIN SELECT RAISE(ABORT, 'synthetic interruption'); END;")?; Ok(())
    }).unwrap();
    let request = publication(
        &f,
        "publish-example",
        &descriptor,
        &snapshot.revision,
        "results/example.txt",
    );
    code(f.call(request.clone()).await, ErrorCode::Unavailable);
    assert_eq!(
        f.proxy
            .journal
            .workspace_snapshot(&f.assignment.workspace_id)
            .unwrap(),
        snapshot
    );
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM runner_artifacts", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM runner_operations WHERE id='publish-example'",
                    [],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            db.execute_batch("DROP TRIGGER interrupt_publication")?;
            Ok(())
        })
        .unwrap();
    restart(&mut f);
    assert!(matches!(
        f.call(request).await,
        Response::ArtifactAccepted { .. }
    ));
    f.cleanup();
}

#[tokio::test]
async fn publication_rejects_collisions_unowned_content_and_stale_leases() {
    let mut f = Fixture::new(FakeBackend {
        host_reply: true,
        ..Default::default()
    });
    let snapshot = staged(&mut f, &[]);
    f.call(f.tool()).await;
    let descriptor = snapshot.files[0].blob.clone();
    for path in ["src", "SRC/second.txt", "src/example.txt/child"] {
        code(
            f.call(publication(
                &f,
                "collision",
                &descriptor,
                &snapshot.revision,
                path,
            ))
            .await,
            ErrorCode::Invalid,
        );
    }
    let foreign = blob(b"foreign content");
    code(
        f.call(publication(
            &f,
            "foreign",
            &foreign,
            &snapshot.revision,
            "results/file.txt",
        ))
        .await,
        ErrorCode::Invalid,
    );
    let mut request = publication(
        &f,
        "stale",
        &descriptor,
        &snapshot.revision,
        "results/file.txt",
    );
    if let Request::PublishArtifact(op) = &mut request {
        op.context.lease.epoch += 1;
    }
    code(f.call(request).await, ErrorCode::StaleLease);
    assert_eq!(
        f.proxy
            .journal
            .workspace_snapshot(&f.assignment.workspace_id)
            .unwrap(),
        snapshot
    );
    f.cleanup();
}

#[test]
fn staging_rejects_metadata_aliases_and_revision_conflicts() {
    let mut f = Fixture::new(FakeBackend::default());
    let snapshot = staged(&mut f, &[]);
    let root = f.root.join("source");
    for paths in [
        vec!["../outside".into()],
        vec!["src/example.txt".into(), "SRC/example.txt".into()],
        vec![".beale/memory.sqlite".into()],
        vec![".git/config".into()],
    ] {
        assert!(
            f.proxy
                .journal
                .stage_directory(
                    &f.assignment.workspace_id,
                    &root,
                    &paths,
                    &[],
                    Some(&snapshot.revision)
                )
                .is_err()
        );
    }
    assert!(
        f.proxy
            .journal
            .stage_directory(
                &f.assignment.workspace_id,
                &root,
                &["src/example.txt".into()],
                &[],
                None
            )
            .is_err()
    );
    assert_eq!(
        f.proxy
            .journal
            .workspace_snapshot(&f.assignment.workspace_id)
            .unwrap(),
        snapshot
    );
    f.cleanup();
}

#[cfg(unix)]
#[test]
fn staging_rejects_file_and_directory_symlinks() {
    let mut f = Fixture::new(FakeBackend::default());
    let snapshot = staged(&mut f, &[]);
    let root = f.root.join("source");
    std::os::unix::fs::symlink("src/example.txt", root.join("linked.txt")).unwrap();
    std::os::unix::fs::symlink("src", root.join("linked")).unwrap();
    for path in ["linked.txt", "linked/example.txt"] {
        assert!(
            f.proxy
                .journal
                .stage_directory(
                    &f.assignment.workspace_id,
                    &root,
                    &[path.into()],
                    &[],
                    Some(&snapshot.revision)
                )
                .is_err()
        );
    }
    f.cleanup();
}

#[tokio::test]
async fn upload_reservations_bound_incomplete_candidates() {
    let f = Fixture::new(FakeBackend::default());
    let bytes = vec![b'x'; MAX_BLOB_CHUNK_BYTES];
    for index in 0..5 {
        let descriptor = Blob {
            sha256: format!("{index:064x}"),
            size: MAX_BLOB_BYTES,
        };
        let response = f
            .call(upload(
                &f,
                &format!("chunk-{index}"),
                &descriptor,
                0,
                &bytes,
            ))
            .await;
        if index < 4 {
            assert!(matches!(
                response,
                Response::BlobStored {
                    complete: false,
                    ..
                }
            ));
        } else {
            code(response, ErrorCode::Unavailable);
        }
    }
    f.cleanup();
}

#[tokio::test]
async fn corrupt_partial_upload_can_be_discarded_and_restarted() {
    let f = Fixture::new(FakeBackend::default());
    let correct = vec![b'a'; MAX_BLOB_CHUNK_BYTES + 1];
    let descriptor = blob(&correct);
    let incorrect = vec![b'b'; MAX_BLOB_CHUNK_BYTES];
    f.call(upload(&f, "bad-first", &descriptor, 0, &incorrect))
        .await;
    code(
        f.call(upload(
            &f,
            "bad-last",
            &descriptor,
            MAX_BLOB_CHUNK_BYTES as u64,
            b"a",
        ))
        .await,
        ErrorCode::Invalid,
    );
    let reset = Request::DiscardUpload(Operation {
        context: f.context("discard"),
        payload: descriptor.clone(),
    });
    assert_eq!(f.call(reset.clone()).await, Response::Accepted);
    assert_eq!(f.call(reset).await, Response::Accepted);
    f.call(upload(
        &f,
        "new-first",
        &descriptor,
        0,
        &correct[..MAX_BLOB_CHUNK_BYTES],
    ))
    .await;
    assert!(matches!(
        f.call(upload(
            &f,
            "new-last",
            &descriptor,
            MAX_BLOB_CHUNK_BYTES as u64,
            b"a"
        ))
        .await,
        Response::BlobStored { complete: true, .. }
    ));
    code(
        f.call(Request::DiscardUpload(Operation {
            context: f.context("discard-complete"),
            payload: descriptor,
        }))
        .await,
        ErrorCode::OperationConflict,
    );
    f.cleanup();
}

#[tokio::test]
async fn upload_receipt_failure_rolls_back_verified_content_and_recovers() {
    let mut f = Fixture::new(FakeBackend::default());
    f.proxy.journal.db.with_connection(|db| {
        db.execute_batch("CREATE TRIGGER interrupt_upload BEFORE UPDATE OF response ON runner_operations WHEN NEW.kind='write_blob' BEGIN SELECT RAISE(ABORT, 'synthetic interruption'); END;")?; Ok(())
    }).unwrap();
    let descriptor = blob(b"example candidate");
    let request = upload(&f, "upload-example", &descriptor, 0, b"example candidate");
    code(f.call(request.clone()).await, ErrorCode::Unavailable);
    f.proxy
        .journal
        .db
        .with_connection(|db| {
            for table in ["runner_blobs", "runner_uploads", "runner_chunks"] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
            }
            db.execute_batch("DROP TRIGGER interrupt_upload")?;
            Ok(())
        })
        .unwrap();
    restart(&mut f);
    assert!(matches!(
        f.call(request).await,
        Response::BlobStored { complete: true, .. }
    ));
    f.cleanup();
}

#[test]
fn staging_requires_registration_and_uses_fresh_revisions_for_repeated_content() {
    let mut f = Fixture::new(FakeBackend::default());
    let registry = beale_workspaces::WorkspaceStore::at(f.root.clone()).unwrap();
    assert!(
        f.proxy
            .journal
            .stage_workspace(&registry, "workspace-missing", &[], &[], None)
            .is_err()
    );
    drop(registry);
    let initial = staged(&mut f, &[]);
    let next = f
        .proxy
        .journal
        .stage_directory(
            &f.assignment.workspace_id,
            &f.root.join("source"),
            &["src/example.txt".into()],
            &[],
            Some(&initial.revision),
        )
        .unwrap();
    assert_ne!(next.revision, initial.revision);
    assert_eq!(next.files, initial.files);
    f.cleanup();
}

#[cfg(windows)]
#[test]
fn staging_rejects_windows_directory_junctions() {
    let mut f = Fixture::new(FakeBackend::default());
    let snapshot = staged(&mut f, &[]);
    let source = f.root.join("source");
    // Directory junction creation does not require symlink privilege.
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(source.join("linked"))
        .arg(source.join("src"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "junction fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        f.proxy
            .journal
            .stage_directory(
                &f.assignment.workspace_id,
                &source,
                &["linked/example.txt".into()],
                &[],
                Some(&snapshot.revision)
            )
            .is_err()
    );
    std::fs::remove_dir(source.join("linked")).unwrap();
    f.cleanup();
}
