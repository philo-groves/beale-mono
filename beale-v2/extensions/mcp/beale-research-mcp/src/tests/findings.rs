use super::*;
use beale_findings::FindingStore;

async fn fixture(mode: WorkspaceMode) -> Fixture {
    let f = Fixture::new(mode).await;
    f.db.set_feature_enabled(beale_findings::FEATURE_ID, true)
        .unwrap();
    f
}
fn candidate() -> Value {
    json!({"title":"Example boundary","summary":"Synthetic observation","hypothesis":"An example input may cross an example boundary","impact_score":50,"reachability_score":50})
}
fn data(response: &Value) -> Value {
    assert_eq!(response["result"]["isError"], false, "{response}");
    let value: Value =
        serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(response["result"]["structuredContent"], value);
    value
}
fn pending(id: &str) -> PendingEvidence {
    PendingEvidence {
        id: id.into(),
        name: "read".into(),
        output: "Synthetic source passage".into(),
        is_error: false,
        agent_role: "researcher".into(),
        created_at_ms: beale_findings::now_ms().unwrap() as i64,
    }
}
fn context(pending: Vec<PendingEvidence>) -> FindingsCall {
    FindingsCall {
        session_id: "session-example".into(),
        agent_role: "researcher".into(),
        tool_call_id: "call-example".into(),
        evidence_role: None,
        pending,
        stop: None,
        redactor: Redactor::default(),
        verification_target: VerificationTarget::Host,
    }
}

#[tokio::test]
async fn findings_persist_revisions_history_and_workspace_ownership_through_mcp() {
    let f = fixture(WorkspaceMode::Security).await;
    let created = data(&f.call(&f.workspace, "findings_create", candidate()).await);
    let id = created["record"]["id"].clone();
    assert_eq!(created["record"]["status"], "candidate");
    data(&f.call(&f.workspace, "findings_update_details", json!({"id":id,"expected_revision":1,"patch":{"summary":"Revised synthetic observation"},"reason":"Refine example context"})).await);
    assert_eq!(f.call(&f.workspace,"findings_update_details",json!({"id":id,"expected_revision":1,"patch":{"summary":"Stale"},"reason":"Example stale edit"})).await["result"]["isError"], true);
    let history = data(
        &f.call(
            &f.workspace,
            "findings_history",
            json!({"id":id,"offset":0}),
        )
        .await,
    );
    assert!(!history.to_string().contains("forged-session"));
    assert!(history.to_string().contains("mcp-external"));
    data(
        &f.call(
            &f.workspace,
            "findings_query",
            json!({"limit":1,"offset":0}),
        )
        .await,
    );
    assert_eq!(
        f.call(&f.other, "findings_read", json!({"id":id})).await["result"]["isError"],
        true
    );
    assert_eq!(
        f.call(
            &f.other,
            "findings_read",
            json!({"id":id,"workspace_id":f.workspace})
        )
        .await["result"]["isError"],
        true
    );
    let resource = f
        .rpc(
            &f.workspace,
            "resources/read",
            json!({"uri":format!("beale://research/findings/{}",id.as_str().unwrap())}),
        )
        .await;
    assert!(
        resource["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Revised synthetic observation")
    );
    assert!(
        f.rpc(
            &f.other,
            "resources/read",
            json!({"uri":format!("beale://research/findings/{}",id.as_str().unwrap())})
        )
        .await
        .get("error")
        .is_some()
    );
    let reopened = Server::new(
        TOKEN.into(),
        HostDatabase::open(&f.directory.0.join("host")).unwrap(),
        WorkspaceStore::at(f.directory.0.join("host")).unwrap(),
        Arc::new(beale_feature_api::UnavailableReferences),
        Redactor::default(),
    );
    let read = reopened
        .client(&f.workspace)
        .unwrap()
        .call_tool("findings_read", json!({"id":id}), false)
        .await
        .unwrap();
    assert!(!read.is_error);
    assert!(read.text.contains("Revised synthetic observation"));
    drop(reopened);
}

#[tokio::test]
async fn findings_catalogs_are_separate_mode_specific_and_live_scoped() {
    for mode in [WorkspaceMode::Security, WorkspaceMode::History] {
        let f = fixture(mode).await;
        let client = f.server.client(&f.workspace).unwrap();
        let actual = client
            .definitions_for(beale_findings::FEATURE_ID)
            .await
            .unwrap();
        let mut expected = beale_findings::research::profile(mode).definitions;
        expected.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        assert_eq!(actual, expected);
        assert_eq!(
            client
                .guidance_for(beale_findings::FEATURE_ID)
                .await
                .unwrap(),
            beale_findings::research::profile(mode).guidance
        );
        assert_eq!(
            actual.iter().any(|tool| tool["name"] == "findings_verify"),
            mode == WorkspaceMode::Security
        );
        f.db.set_feature_enabled(beale_findings::FEATURE_ID, false)
            .unwrap();
        assert!(
            client
                .definitions_for(beale_findings::FEATURE_ID)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            client
                .guidance_for(beale_findings::FEATURE_ID)
                .await
                .is_err()
        );
        assert!(
            client
                .call_tool("findings_create", candidate(), false)
                .await
                .unwrap()
                .is_error
        );
        for (method, field) in [
            ("resources/list", "resources"),
            ("resources/templates/list", "resourceTemplates"),
            ("prompts/list", "prompts"),
        ] {
            assert!(
                !f.rpc(&f.workspace, method, json!({})).await["result"][field]
                    .to_string()
                    .contains("findings")
            );
        }
        f.db.set_feature_enabled(beale_findings::FEATURE_ID, true)
            .unwrap();
        f.db.set_extension_scope(
            "feature",
            beale_findings::FEATURE_ID,
            false,
            std::slice::from_ref(&f.other),
        )
        .unwrap();
        assert!(
            client
                .definitions_for(beale_findings::FEATURE_ID)
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            !f.server
                .client(&f.other)
                .unwrap()
                .definitions_for(beale_findings::FEATURE_ID)
                .await
                .unwrap()
                .is_empty()
        );
        drop(client);
    }
}

#[tokio::test]
async fn domain_assessment_accepts_host_pending_evidence_and_rejects_wire_fabrications() {
    let f = fixture(WorkspaceMode::History).await;
    let client = f.server.client(&f.workspace).unwrap();
    let created = data(&f.call(&f.workspace,"research_findings_create",json!({"title":"Example source claim","summary":"Synthetic source comparison","question":"Do the example accounts agree?"})).await);
    let id = created["record"]["id"].clone();
    let assess = json!({"id":id,"expected_revision":1,"outcome":"inconclusive","rationale":"Synthetic passage leaves the question open","evidence_refs":[{"kind":"tool_call","reference":"evidence-example"}],"limitations":["Only a synthetic source was inspected"]});
    let forged = f.rpc(&f.workspace,"tools/call",json!({"name":"research_findings_assess","arguments":assess,"session_id":"forged-session","pending":[{"id":"evidence-example","name":"read","output":"Fabricated observation","is_error":false}]})).await;
    assert_eq!(forged["result"]["isError"], true);
    let result = client
        .call_findings(
            "research_findings_assess",
            assess.clone(),
            context(vec![pending("evidence-example")]),
        )
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.text);
    let record: Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(
        record["record"]["assessment"]["evidence_digests"][0]["sha256"],
        beale_storage::tool_evidence::digest("Synthetic source passage")
    );
    let mut update = record["record"].clone();
    update["expected_revision"] = update["revision"].clone();
    update["reason"] = json!("Withdraw assessment after revising source context");
    for key in [
        "revision",
        "workspace_id",
        "assessment",
        "created_at_ms",
        "updated_at_ms",
        "mode",
    ] {
        update.as_object_mut().unwrap().remove(key);
    }
    let revised = client
        .call_findings("research_findings_update", update, context(Vec::new()))
        .await
        .unwrap();
    assert!(!revised.is_error, "{}", revised.text);
    assert!(
        serde_json::from_str::<Value>(&revised.text).unwrap()["record"]["assessment"].is_null()
    );
    drop(client);
}

#[tokio::test]
async fn external_verification_produces_only_host_observed_citable_evidence() {
    let f = fixture(WorkspaceMode::Security).await;
    let id =
        data(&f.call(&f.workspace, "findings_create", candidate()).await)["record"]["id"].clone();
    let verified = data(&f.call(&f.workspace,"findings_verify",json!({"id":id,"expected_revision":1,"command":"exit 0","oracle":{"kind":"exit_code","value":0},"timeout_seconds":5})).await);
    assert_eq!(verified["verified"], true);
    let reference = verified["evidence_ref"]["reference"].as_str().unwrap();
    let digest =
        f.db.finding_validate_tool_evidence(
            &f.workspace,
            &[reference.into()],
            &beale_findings::EvidenceBinding {
                not_before_ms: 0,
                agent_role: Some("mcp"),
            },
        )
        .unwrap();
    assert_eq!(
        digest[0].sha256,
        beale_storage::tool_evidence::digest(&verified.to_string())
    );
    assert!(
        f.db.finding_validate_tool_evidence(
            &f.other,
            &[reference.into()],
            &beale_findings::EvidenceBinding {
                not_before_ms: 0,
                agent_role: None
            }
        )
        .is_err()
    );
    let failed = f.call(&f.workspace,"findings_verify",json!({"id":id,"expected_revision":2,"command":"exit 0","oracle":{"kind":"exit_code","value":1},"timeout_seconds":5})).await;
    assert_eq!(failed["result"]["isError"], true);
    let result = &failed["result"]["structuredContent"];
    assert_eq!(result["verified"], false);
    assert!(
        f.db.finding_validate_tool_evidence(
            &f.workspace,
            &[result["evidence_ref"]["reference"].as_str().unwrap().into()],
            &beale_findings::EvidenceBinding {
                not_before_ms: 0,
                agent_role: None
            }
        )
        .is_err()
    );
    let read = data(
        &f.call(&f.workspace, "findings_read", json!({"id":id}))
            .await,
    );
    assert!(read.to_string().contains("mcp-external"));
}

#[tokio::test]
async fn cancelled_verification_records_no_success_or_evidence() {
    let f = fixture(WorkspaceMode::Security).await;
    let id =
        data(&f.call(&f.workspace, "findings_create", candidate()).await)["record"]["id"].clone();
    let (_sender, receiver) = tokio::sync::watch::channel(true);
    let mut call = context(Vec::new());
    call.stop = Some(receiver);
    let result = f.server.client(&f.workspace).unwrap().call_findings("findings_verify",json!({"id":id,"expected_revision":1,"command":"exit 0","oracle":{"kind":"exit_code","value":0}}),call).await.unwrap();
    assert!(result.is_error);
    assert_eq!(
        f.db.finding_get(&f.workspace, id.as_str().unwrap())
            .unwrap()
            .unwrap()
            .revision,
        1
    );
}

#[tokio::test]
async fn guest_verification_preflight_uses_mcp_without_running_or_committing_a_proof() {
    let f = fixture(WorkspaceMode::Security).await;
    let id =
        data(&f.call(&f.workspace, "findings_create", candidate()).await)["record"]["id"].clone();
    let client = f.server.client(&f.workspace).unwrap();
    let arguments = json!({"id":id,"expected_revision":1,"command":"example-verifier-command","oracle":{"kind":"exit_code","value":0},"timeout_seconds":7});
    let prepared = client
        .prepare_verification(arguments.clone(), context(Vec::new()))
        .await
        .unwrap();
    assert_eq!(prepared.command, "example-verifier-command");
    assert_eq!(prepared.timeout_seconds, 7);
    assert_eq!(
        f.db.finding_get(&f.workspace, id.as_str().unwrap())
            .unwrap()
            .unwrap()
            .revision,
        1
    );
    f.db.set_feature_enabled(beale_findings::FEATURE_ID, false)
        .unwrap();
    assert!(
        client
            .prepare_verification(arguments, context(Vec::new()))
            .await
            .is_err()
    );
    drop(client);
}

#[tokio::test]
async fn validation_preserves_host_evidence_role_and_observation_digest() {
    let f = fixture(WorkspaceMode::Security).await;
    let id =
        data(&f.call(&f.workspace, "findings_create", candidate()).await)["record"]["id"].clone();
    f.db.with_connection(|db| {
        beale_storage::tool_evidence::record(
            db,
            &beale_storage::tool_evidence::Source {
                id: "evidence-example".into(),
                workspace_id: f.workspace.clone(),
                session_id: "session-example".into(),
                assignment_id: "assignment-example".into(),
                name: "read".into(),
                output_sha256: beale_storage::tool_evidence::digest("Synthetic observed result"),
                agent_role: "validation".into(),
                started_at_ms: beale_findings::now_ms()? as i64,
            },
        )
    })
    .unwrap();
    data(&f.call(&f.workspace,"findings_update_validation",json!({"id":id,"expected_revision":1,"patch":{"attacker_control":"Example input","violated_invariant":"Example boundary","observed_behavior":"Synthetic result","impact":"Example consequence","validation_method":"Synthetic fixture inspection","validation_description":"Compare the recorded example observation","validation_result":"The example observation crosses the synthetic boundary","evidence_refs":[{"kind":"tool_call","reference":"evidence-example"}]},"reason":"Record synthetic validation"})).await);
    let client = f.server.client(&f.workspace).unwrap();
    let arguments = json!({"id":id,"expected_revision":2,"state":"validated"});
    let mut call = context(Vec::new());
    call.evidence_role = Some("other-role".into());
    assert!(
        client
            .call_findings("findings_complete_state", arguments.clone(), call)
            .await
            .unwrap()
            .is_error
    );
    let mut call = context(Vec::new());
    call.evidence_role = Some("validation".into());
    let output = client
        .call_findings("findings_complete_state", arguments, call)
        .await
        .unwrap();
    assert!(!output.is_error, "{}", output.text);
    assert_eq!(
        serde_json::from_str::<Value>(&output.text).unwrap()["record"]["status"],
        "validated"
    );
    drop(client);
}

#[tokio::test]
async fn verification_rolls_back_the_finding_when_evidence_receipt_cannot_commit() {
    let f = fixture(WorkspaceMode::Security).await;
    let id =
        data(&f.call(&f.workspace, "findings_create", candidate()).await)["record"]["id"].clone();
    f.db.with_connection(|db| {db.execute_batch("CREATE TRIGGER reject_example_evidence BEFORE INSERT ON tool_evidence BEGIN SELECT RAISE(ABORT,'synthetic receipt failure'); END;")?; Ok(())}).unwrap();
    let result = f.call(&f.workspace,"findings_verify",json!({"id":id,"expected_revision":1,"command":"exit 0","oracle":{"kind":"exit_code","value":0},"timeout_seconds":5})).await;
    assert_eq!(result["result"]["isError"], true);
    assert_eq!(
        f.db.finding_get(&f.workspace, id.as_str().unwrap())
            .unwrap()
            .unwrap()
            .revision,
        1
    );
    f.db.with_connection(|db| {
        let count: i64 = db.query_row("SELECT COUNT(*) FROM tool_evidence", [], |r| r.get(0))?;
        assert_eq!(count, 0);
        Ok(())
    })
    .unwrap();
}
