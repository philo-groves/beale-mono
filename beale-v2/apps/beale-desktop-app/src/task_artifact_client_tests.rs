use super::*;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::post,
};
use std::sync::{Arc, Mutex};
#[derive(Clone)]
struct Server {
    entries: Vec<artifact::Entry>,
    bytes: Vec<u8>,
    requests: Arc<Mutex<Vec<u64>>>,
    fail: Arc<Mutex<bool>>,
    corrupt: Arc<Mutex<bool>>,
}
async fn manifest(
    State(s): State<Server>,
    headers: HeaderMap,
    Json(q): Json<wire::Manifest>,
) -> impl IntoResponse {
    assert_eq!(headers["authorization"], "Bearer example-token");
    q.validate().unwrap();
    Json(wire::ManifestPage {
        selection: q.selection,
        offset: q.offset,
        entries: s.entries,
        next: None,
    })
}
async fn read(State(s): State<Server>, Json(q): Json<wire::Read>) -> axum::response::Response {
    q.validate().unwrap();
    s.requests.lock().unwrap().push(q.offset);
    if q.offset > 0 && std::mem::take(&mut *s.fail.lock().unwrap()) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let mut bytes = s.bytes[q.offset as usize..q.offset as usize + q.length as usize].to_vec();
    if *s.corrupt.lock().unwrap() {
        bytes[0] ^= 1;
    }
    ([("content-type", "application/octet-stream")], bytes).into_response()
}
struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let p =
            std::env::temp_dir().join(format!("beale-download-example-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn item(directory: bool, bytes: u64) -> wire::Item {
    wire::Item {
        directory,
        file_name: "example-output".into(),
        agent_label: "worker".into(),
        artifact: artifact::Artifact {
            id: "artifact-example".into(),
            evidence_ref: "artifact:artifact-example".into(),
            name: "Example output".into(),
            description: "Synthetic output".into(),
            source: artifact::Source::Artifact,
            source_path: "output".into(),
            entries: if directory { 3 } else { 1 },
            bytes,
            created_at_ms: 1,
            provenance: artifact::Provenance {
                workspace_id: "workspace-example".into(),
                task_id: Some("task-example".into()),
                attempt_id: Some("attempt-example".into()),
                run_id: "run-example".into(),
                agent_id: "agent-example".into(),
                assignment_id: "assignment-example".into(),
                operation_id: "operation-example".into(),
            },
        },
    }
}

#[test]
fn suggested_download_names_cannot_escape_the_selected_folder() {
    let mut value = item(true, 0);
    for name in [
        "../output",
        "nested/output",
        "C:\\output",
        "/output",
        "..",
        "",
        "NUL.txt",
    ] {
        value.file_name = name.into();
        assert!(
            value.validate("workspace-example", "task-example").is_err(),
            "{name}"
        );
    }
    value.file_name = "example-output".into();
    assert!(value.validate("workspace-example", "task-example").is_ok());
}
async fn server(
    f: &Fixture,
    directory: bool,
    corrupt: bool,
) -> (Server, String, tokio::task::JoinHandle<()>) {
    let bytes = vec![b'e'; artifact::CHUNK_BYTES + 17];
    let source = f.0.join("source");
    std::fs::write(&source, &bytes).unwrap();
    let file = artifact::Entry {
        path: if directory { "example.bin" } else { "" }.into(),
        directory: false,
        size: bytes.len() as u64,
        sha256: io::digest(&source).unwrap(),
        executable: false,
    };
    let entries = if directory {
        vec![
            artifact::Entry {
                path: String::new(),
                directory: true,
                size: 0,
                sha256: String::new(),
                executable: false,
            },
            artifact::Entry {
                path: "empty".into(),
                directory: true,
                size: 0,
                sha256: String::new(),
                executable: false,
            },
            file,
        ]
    } else {
        vec![file]
    };
    let s = Server {
        entries,
        bytes,
        requests: Arc::default(),
        fail: Arc::new(Mutex::new(!corrupt)),
        corrupt: Arc::new(Mutex::new(corrupt)),
    };
    let app = Router::new()
        .route(wire::MANIFEST_PATH, post(manifest))
        .route(wire::READ_PATH, post(read))
        .with_state(s.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (s, base, task)
}
#[tokio::test]
async fn restarted_desktop_recovers_file_and_directory_downloads_without_repeating_chunks() {
    use crate::task_download_journal as journal;
    for directory in [false, true] {
        let f = Fixture::new();
        let (s, base, server) = server(&f, directory, false).await;
        let root = f.0.join("journal");
        let destination = f.0.join("download");
        let record =
            journal::Record::new(item(directory, s.bytes.len() as u64), destination.clone());
        let spool = record.spool();
        let http = reqwest::Client::new();
        assert!(
            resume_from(&http, &base, "example-token", &root, &record, |_| {})
                .await
                .is_err()
        );
        assert!(!destination.exists());
        drop(record);
        drop(http);
        // Fresh Desktop state discovers its destination, immutable selection and actual saved bytes.
        assert!(
            journal::recover(&root, "workspace-foreign", "task-example")
                .unwrap()
                .is_empty()
        );
        assert!(
            journal::recover(&root, "workspace-example", "task-foreign")
                .unwrap()
                .is_empty()
        );
        let mut recovered = journal::recover(&root, "workspace-example", "task-example").unwrap();
        assert_eq!(recovered.len(), 1);
        let saved = recovered.remove(0);
        assert_eq!(saved.received, artifact::CHUNK_BYTES as u64);
        assert_eq!(saved.record.destination, destination);
        resume_from(
            &reqwest::Client::new(),
            &base,
            "example-token",
            &root,
            &saved.record,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(
            *s.requests.lock().unwrap(),
            vec![
                0,
                artifact::CHUNK_BYTES as u64,
                artifact::CHUNK_BYTES as u64
            ]
        );
        let file = if directory {
            assert!(destination.join("empty").is_dir());
            destination.join("example.bin")
        } else {
            destination.clone()
        };
        assert_eq!(std::fs::read(file).unwrap(), s.bytes);
        assert!(!spool.exists());
        assert!(
            journal::recover(&root, "workspace-example", "task-example")
                .unwrap()
                .is_empty()
        );
        let fresh = journal::Record::new(saved.record.item, destination);
        assert!(
            resume_from(
                &reqwest::Client::new(),
                &base,
                "example-token",
                &root,
                &fresh,
                |_| {}
            )
            .await
            .is_err()
        );
        server.abort();
    }
}
#[tokio::test]
async fn restart_after_install_or_completion_receipt_preserves_installed_content() {
    use crate::task_download_journal as journal;
    for completed in [false, true] {
        let f = Fixture::new();
        let (s, base, server) = server(&f, true, false).await;
        *s.fail.lock().unwrap() = false;
        let root = f.0.join("journal");
        let record = journal::Record::new(item(true, s.bytes.len() as u64), f.0.join("download"));
        journal::prepare(&root, &record).unwrap();
        download_from(
            &reqwest::Client::new(),
            &base,
            "example-token",
            &record.item,
            &record.destination,
            &record.spool(),
            |_| {},
        )
        .await
        .unwrap();
        if completed {
            io::save(&root.join(format!("{}.done", record.id)), &record).unwrap();
            // Simulate a crash partway through recursive cache cleanup.
            std::fs::remove_file(record.spool().join("selection.json")).unwrap();
        }
        let requests = s.requests.lock().unwrap().len();
        let recovered = journal::recover(&root, "workspace-example", "task-example").unwrap();
        if completed {
            assert!(recovered.is_empty());
        } else {
            assert_eq!(recovered[0].received, s.bytes.len() as u64);
            resume_from(
                &reqwest::Client::new(),
                &base,
                "example-token",
                &root,
                &recovered[0].record,
                |_| {},
            )
            .await
            .unwrap();
        }
        assert_eq!(s.requests.lock().unwrap().len(), requests);
        assert_eq!(
            std::fs::read(record.destination.join("example.bin")).unwrap(),
            s.bytes
        );
        assert!(!record.spool().exists());
        server.abort();
    }
}
#[test]
fn missing_cache_and_damaged_neighbor_record_do_not_erase_recovery_intent() {
    use crate::task_download_journal as journal;
    let f = Fixture::new();
    let root = f.0.join("journal");
    let record = journal::Record::new(item(false, 10), f.0.join("download"));
    journal::prepare(&root, &record).unwrap();
    std::fs::write(root.join("damaged.json"), b"incomplete JSON").unwrap();
    let records = journal::recover(&root, "workspace-example", "task-example").unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].record, record);
    assert_eq!(records[0].received, 0);
    let mut changed = record.clone();
    changed.destination = f.0.join("other");
    assert!(journal::prepare(&root, &changed).is_err());
    let _lock = journal::lock(&root, &record).unwrap();
    assert!(journal::lock(&root, &record).is_err());
}
#[tokio::test]
async fn corrupted_download_is_not_installed() {
    let f = Fixture::new();
    let (s, base, server) = server(&f, false, true).await;
    let destination = f.0.join("download");
    let spool = f.0.join(".beale-download-example");
    assert!(
        download_from(
            &reqwest::Client::new(),
            &base,
            "example-token",
            &item(false, s.bytes.len() as u64),
            &destination,
            &spool,
            |_| {}
        )
        .await
        .is_err()
    );
    assert!(!destination.exists());
    *s.corrupt.lock().unwrap() = false;
    download_from(
        &reqwest::Client::new(),
        &base,
        "example-token",
        &item(false, s.bytes.len() as u64),
        &destination,
        &spool,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&destination).unwrap(), s.bytes);
    server.abort();
}
