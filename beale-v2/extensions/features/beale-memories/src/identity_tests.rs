use super::*;

#[test]
fn migration_preserves_assertions_and_duplicate_names_resolve_by_key() {
    let root =
        std::env::temp_dir().join(format!("beale-memory-identity-example-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let store = MemoryStore::open(&root).unwrap();
    let job = MemoryTurnJob {
        id: 1,
        workspace_id: "workspace-example".into(),
        session_id: "session-example".into(),
        turn_number: 1,
        agent_id: "main".into(),
    };
    let extraction = |entities, subject: &str| {
        serde_json::from_value::<Extraction>(json!({
        "entities":entities,"assertions":[{"kind":"target_behavior","subject":subject,
        "predicate":"parses","value":"synthetic input","statement":"Synthetic parser observation","status":"provisional"}]
    })).unwrap()
    };
    store.commit(&job,"example-model",extraction(json!([{"key":"first","name":"Parser","kind":"component","canonical_ref":"example:first"}]),"first")).unwrap();
    // Recreate the v1 uniqueness constraint before exercising the upgrade.
    store.with_connection(|db| { db.execute_batch("CREATE UNIQUE INDEX legacy_name ON entities(workspace_id,name_key); PRAGMA user_version=1;")?; Ok(()) }).unwrap();
    drop(store);
    let store = MemoryStore::open(&root).unwrap();
    assert_eq!(store.counts("workspace-example").unwrap(), (1, 1, 1));
    let next = MemoryTurnJob {
        id: 2,
        turn_number: 2,
        ..job.clone()
    };
    store.commit(&next,"example-model",extraction(json!([{"key":"second","name":"Parser","kind":"component","canonical_ref":"example:second"}]),"second")).unwrap();
    assert_eq!(store.counts("workspace-example").unwrap(), (2, 2, 2));
    let ambiguous = MemoryTurnJob {
        id: 3,
        turn_number: 3,
        ..job
    };
    assert!(
        store
            .commit(&ambiguous, "example-model", extraction(json!([]), "Parser"))
            .is_err()
    );
    assert!(!store.processed(3).unwrap());
    store
        .with_connection(|db| {
            let violations: i64 =
                db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(violations, 0);
            let subjects: i64 = db.query_row(
                "SELECT count(DISTINCT subject_id) FROM assertions",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(subjects, 2);
            Ok(())
        })
        .unwrap();
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}
