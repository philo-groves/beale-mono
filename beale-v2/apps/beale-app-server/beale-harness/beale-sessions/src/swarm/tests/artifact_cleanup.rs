use super::*;
use beale_contracts::swarm::artifacts::*;

fn transfer(
    f: &Fixture,
    operation: &str,
) -> (beale_swarm::artifacts::Store, Transfer, std::path::PathBuf) {
    let store = beale_swarm::artifacts::Store::open(f.service.db.clone()).unwrap();
    let actor = store.provenance(&f.root, operation).unwrap();
    let beale_swarm::artifacts::Started::Transfer(t) = store
        .start(
            actor,
            PUBLISH,
            json!({"path":"example.bin","name":"Example","description":""}),
            &f.path,
            1,
        )
        .unwrap()
    else {
        panic!()
    };
    for command in [
        Command::Entry {
            index: 0,
            entry: Entry {
                path: String::new(),
                directory: false,
                size: 7,
                sha256: "50d858e0985ecc7f60418aaf0cc5ab587f42c2570a884095a9e8ccacd0f6545c".into(),
                executable: false,
            },
        },
        Command::Seal { count: 1 },
        Command::Write {
            index: 0,
            offset: 0,
            bytes: b"exam".to_vec(),
        },
    ] {
        store
            .rpc(
                &f.root.workspace_id,
                &f.root.lease.assignment_id,
                Rpc {
                    transfer_id: t.id.clone(),
                    command,
                },
            )
            .unwrap();
    }
    let path = f.path.join("swarm-artifacts").join(&t.id);
    (store, t, path)
}

#[tokio::test]
async fn artifact_cleanup_preserves_expired_uncertain_and_disabled_work_until_terminal() {
    let f = Fixture::new().await;
    let (store, t, path) = transfer(&f, "pending-artifact");
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        0
    );
    f.service.db.with_connection(|db|{db.execute("UPDATE runner_assignments SET document=json_set(document,'$.lease_expires_at_ms',1) WHERE id=?1",[&f.root.lease.assignment_id])?;Ok(())}).unwrap();
    f.service.tick().await.unwrap();
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        0
    );
    assert!(path.join("0.data").exists());
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, true)
        .unwrap();
    f.complete(&f.root.lease.assignment_id, Ending::Stopped);
    // The runner's completion alone does not retire a still-uncertain lineage.
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        0
    );
    f.service.tick().await.unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        1
    );
    assert!(!path.exists());
    assert!(
        matches!(store.rpc(&f.root.workspace_id,&f.root.lease.assignment_id,Rpc{transfer_id:t.id,command:Command::Probe}).unwrap(),beale_swarm::artifacts::Outcome::Committed{value,..} if value["failed"]==true)
    );
}

#[tokio::test]
async fn artifact_cleanup_uses_committed_tool_failures_but_not_indeterminate_responses() {
    let f = Fixture::new().await;
    let (_, _, path) = transfer(&f, "failed-artifact");
    let response = Response::ToolResult(ToolResult {
        model_output: "Synthetic source unavailable".into(),
        is_error: true,
        review_unavailable: false,
        committed_operations: vec!["failed-artifact".into()],
    });
    f.service.db.with_connection(|db|{db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request) VALUES(?1,'failed-artifact',0,'call_tool','example','indeterminate',?2,'{}')",params![f.root.lease.assignment_id,serde_json::to_string(&response)?])?;Ok(())}).unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        0
    );
    assert!(path.exists());
    f.service.db.with_connection(|db|{db.execute("UPDATE runner_operations SET state='committed' WHERE assignment_id=?1 AND id='failed-artifact'",[&f.root.lease.assignment_id])?;Ok(())}).unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        1
    );
    assert!(!path.exists());
    let saved:String=f.service.db.with_connection(|db|Ok(db.query_row("SELECT response FROM runner_operations WHERE assignment_id=?1 AND id='failed-artifact'",[&f.root.lease.assignment_id],|r|r.get(0))?)).unwrap();
    assert_eq!(serde_json::from_str::<Response>(&saved).unwrap(), response);
}

#[tokio::test]
async fn artifact_cleanup_keeps_unresolved_operations_even_on_a_terminal_agent() {
    let f = Fixture::new().await;
    let (_, _, path) = transfer(&f, "unfinished-artifact");
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    f.service.db.with_connection(|db|{db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,response,request) VALUES(?1,'unknown-execution',0,'call_tool','example','indeterminate',NULL,'{}')",[&f.root.lease.assignment_id])?;Ok(())}).unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        0
    );
    assert!(path.exists());
    f.service.db.with_connection(|db|{db.execute("UPDATE runner_operations SET state='committed' WHERE assignment_id=?1 AND id='unknown-execution'",[&f.root.lease.assignment_id])?;Ok(())}).unwrap();
    assert_eq!(
        f.service.cleanup_artifacts(None).await.unwrap().reclaimed,
        1
    );
}
