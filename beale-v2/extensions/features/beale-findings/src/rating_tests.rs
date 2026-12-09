use super::*;

#[test]
fn candidate_scores_are_required_bounded_and_exposed_before_screening() {
    let (root, db, _) = tests::evidence_fixture();
    let context = tests::context(&[]);
    let valid = json!({"title":"Example scored candidate","summary":"Synthetic observation","hypothesis":"Synthetic boundary hypothesis","impact_score":90,"reachability_score":86});
    for field in ["impact_score", "reachability_score"] {
        for bad in [Value::Null, json!(-1), json!(101), json!(1.5), json!("50")] {
            let mut args = valid.clone();
            args[field] = bad;
            assert!(execute(&db, &context, CREATE, &args).is_err());
        }
        let mut args = valid.clone();
        args.as_object_mut().unwrap().remove(field);
        assert!(execute(&db, &context, CREATE, &args).is_err());
    }
    let output: Value =
        serde_json::from_str(&execute(&db, &context, CREATE, &valid).unwrap()).unwrap();
    let summary: Summary = serde_json::from_value(output["record"].clone()).unwrap();
    assert_eq!(summary.status, Status::Candidate);
    assert_eq!(summary.score(), Some(176));
    assert_eq!(summary.rating(), Some(findings::Rating::Critical));
    let saved = db
        .finding_get(context.workspace_id, &summary.id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.state.candidate.impact_score, Some(90));
    assert!(saved.state.screened.is_none());
    let tool = definitions()
        .into_iter()
        .find(|tool| tool["name"] == CREATE)
        .unwrap();
    for field in ["impact_score", "reachability_score"] {
        assert!(
            tool["parameters"]["required"]
                .as_array()
                .unwrap()
                .contains(&json!(field))
        );
    }
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn session_rating_tracks_current_findings_and_excludes_rejected_or_other_sessions() {
    let (root, db, initial) = tests::evidence_fixture();
    let context = tests::context(&[]);
    assert_eq!(
        session_score(&db, context.workspace_id, "session-other").unwrap(),
        None
    );
    assert_eq!(
        session_score(&db, "workspace-other", context.session_id).unwrap(),
        None
    );
    assert_eq!(
        session_score(&db, context.workspace_id, context.session_id).unwrap(),
        Some(100)
    );
    let args = json!({"title":"Example high candidate","summary":"Synthetic observation","hypothesis":"Synthetic hypothesis","impact_score":100,"reachability_score":80});
    let output: Value =
        serde_json::from_str(&execute(&db, &context, CREATE, &args).unwrap()).unwrap();
    let id = output["record"]["id"].as_str().unwrap();
    assert_eq!(
        session_score(&db, context.workspace_id, context.session_id).unwrap(),
        Some(180)
    );
    execute(&db, &context, tools::CANDIDATE, &json!({"id":id,"expected_revision":1,"patch":{"impact_score":70,"reachability_score":40},"reason":"Revise synthetic assessment"})).unwrap();
    assert_eq!(
        session_score(&db, context.workspace_id, context.session_id).unwrap(),
        Some(110)
    );
    execute(
        &db,
        &context,
        REJECT,
        &json!({"id":id,"expected_revision":2,"reason":"Synthetic counterexample"}),
    )
    .unwrap();
    assert_eq!(
        session_score(&db, context.workspace_id, context.session_id).unwrap(),
        Some(100)
    );
    execute(
        &db,
        &context,
        REJECT,
        &json!({"id":initial,"expected_revision":2,"reason":"Synthetic counterexample"}),
    )
    .unwrap();
    assert_eq!(
        session_score(&db, context.workspace_id, context.session_id).unwrap(),
        None
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn session_findings_page_uses_creation_lineage_and_current_ratings() {
    let (root, db, initial) = tests::evidence_fixture();
    let context = tests::context(&[]);
    let args = json!({"title":"Example high candidate","summary":"Synthetic observation","hypothesis":"Synthetic hypothesis","impact_score":100,"reachability_score":80});
    let output: Value =
        serde_json::from_str(&execute(&db, &context, CREATE, &args).unwrap()).unwrap();
    let high_id = output["record"]["id"].as_str().unwrap();
    let other = ToolContext {
        session_id: "session-other",
        ..tests::context(&[])
    };
    execute(&db, &other, CREATE, &args).unwrap();

    let first = session_page(&db, context.workspace_id, context.session_id, 0, 1).unwrap();
    assert_eq!(first.records.len(), 1);
    assert_eq!(first.records[0].rating, findings::Rating::Critical);
    assert_eq!(first.next_offset, Some(1));
    let second = session_page(&db, context.workspace_id, context.session_id, 1, 1).unwrap();
    assert_eq!(second.records.len(), 1);
    assert_eq!(second.records[0].id, initial);
    assert_eq!(second.records[0].rating, findings::Rating::Low);
    assert_eq!(second.next_offset, None);

    execute(&db, &context, tools::CANDIDATE, &json!({"id":high_id,"expected_revision":1,"patch":{"impact_score":70,"reachability_score":40},"reason":"Revise synthetic assessment"})).unwrap();
    let revised = session_page(&db, context.workspace_id, context.session_id, 0, 50).unwrap();
    assert_eq!(revised.records[0].rating, findings::Rating::Medium);
    execute(
        &db,
        &context,
        REJECT,
        &json!({"id":high_id,"expected_revision":2,"reason":"Synthetic counterexample"}),
    )
    .unwrap();
    assert_eq!(
        session_page(&db, context.workspace_id, context.session_id, 0, 50)
            .unwrap()
            .records
            .len(),
        1
    );
    assert!(
        session_page(&db, context.workspace_id, "session-missing", 0, 50)
            .unwrap()
            .records
            .is_empty()
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn screening_overrides_candidate_scores_and_legacy_candidates_stay_readable() {
    let (root, db, id) = tests::evidence_fixture();
    let mut record = db.finding_get("workspace-example", &id).unwrap().unwrap();
    record.state.screened = Some(Screened {
        impact_score: Some(95),
        reachability_score: Some(85),
        ..Default::default()
    });
    assert_eq!(Summary::from(&record).score(), Some(180));
    let mut document = serde_json::to_value(record).unwrap();
    for field in ["impact_score", "reachability_score"] {
        document["state"]["candidate"]
            .as_object_mut()
            .unwrap()
            .remove(field);
    }
    document["state"]["screened"] = Value::Null;
    let legacy: Finding = serde_json::from_value(document.clone()).unwrap();
    assert_eq!(Summary::from(&legacy).score(), None);
    db.with_connection(|db| {
        db.execute(
            "UPDATE findings SET record_json=?1 WHERE workspace_id='workspace-example' AND id=?2",
            beale_storage::rusqlite::params![document.to_string(), id],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        session_score(&db, "workspace-example", "session-example").unwrap(),
        Some(0)
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
