use super::*;
use beale_contracts::evidence::{ObjectRef, Resolution};
use beale_feature_api::ReferenceResolver;
use std::sync::Mutex;

struct Owner(Mutex<Resolution>);
impl ReferenceResolver for Owner {
    fn resolve(&self, workspace: &str, _: &ObjectRef) -> Result<Resolution, String> {
        assert_eq!(workspace, "workspace-example");
        Ok(self.0.lock().unwrap().clone())
    }
}

#[test]
fn citing_a_verification_result_does_not_change_its_tested_inputs() {
    let (root, db, id) = tests::evidence_fixture();
    let context = tests::context(&[]);
    let request = VerifyRequest::parse(&json!({"id":id,"expected_revision":2,"command":"./example-proof","oracle":{"kind":"exit_code","value":0}})).unwrap();
    let runs = (0..VERIFY_RUNS)
        .map(|_| VerifyRun::observe(&request.oracle, Some(0), "Synthetic observation", "", 1))
        .collect();
    record_verification(
        &db,
        &context,
        &request,
        "verification-example",
        "main",
        runs,
    )
    .unwrap();
    let output: Value = serde_json::from_str(&execute(&db,&context,tools::VALIDATION,&json!({"id":id,"expected_revision":3,"reason":"Cite the host reproduction","patch":{"evidence_refs":[{"kind":"tool_call","reference":"verification-example"}]}})).unwrap()).unwrap();
    assert_eq!(output["record"]["verified"], true);
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn verification_follows_inputs_and_reopening_preserves_history() {
    for (tool, patch) in [
        (
            tools::CANDIDATE,
            json!({"hypothesis":"A revised synthetic hypothesis"}),
        ),
        (
            tools::VALIDATION,
            json!({"validation_result":"A different synthetic observation"}),
        ),
        (
            tools::DETAILS,
            json!({"target_snapshots":[{"kind":"repository_commit","locator":"https://example.test/repo","version":"a".repeat(40),"environment":"Synthetic configuration","observed_at_ms":1}]}),
        ),
    ] {
        let (root, db, id) = tests::evidence_fixture();
        let context = tests::context(&[]);
        let request = VerifyRequest::parse(&json!({"id":id,"expected_revision":2,"command":"./example-proof","oracle":{"kind":"exit_code","value":0}})).unwrap();
        let runs = (0..VERIFY_RUNS)
            .map(|_| VerifyRun::observe(&request.oracle, Some(0), "Synthetic result", "", 1))
            .collect();
        record_verification(&db, &context, &request, "tool-example", "main", runs).unwrap();
        assert!(
            db.finding_get("workspace-example", &id)
                .unwrap()
                .unwrap()
                .verified()
        );
        let result: Value = serde_json::from_str(&execute(&db,&context,tool,&json!({"id":id,"expected_revision":3,"patch":patch,"reason":"Revised synthetic inputs"})).unwrap()).unwrap();
        assert_eq!(result["record"]["verified"], false);
        let saved = db.finding_get("workspace-example", &id).unwrap().unwrap();
        assert!(
            saved
                .state
                .validated
                .unwrap()
                .verification
                .unwrap()
                .verified
        );
        execute(
            &db,
            &context,
            REJECT,
            &json!({"id":id,"expected_revision":4,"reason":"Synthetic counterexample"}),
        )
        .unwrap();
        assert!(
            execute(
                &db,
                &context,
                REOPEN,
                &json!({"id":id,"expected_revision":4,"reason":"New synthetic evidence"})
            )
            .is_err()
        );
        let reopened: Value = serde_json::from_str(
            &execute(
                &db,
                &context,
                REOPEN,
                &json!({"id":id,"expected_revision":5,"reason":"New synthetic evidence"}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(reopened["record"]["status"], "candidate");
        assert_eq!(reopened["record"]["verified"], false);
        let history = db
            .finding_get_page("workspace-example", &id, Some(0))
            .unwrap()
            .unwrap();
        assert!(
            history.record.history[0]
                .before_json
                .contains("Synthetic counterexample")
        );
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn missing_links_reject_but_disabled_owners_preserve_and_recheck_bindings() {
    let (root, db, id) = tests::evidence_fixture();
    let owner = Owner(Mutex::new(Resolution::Missing));
    let pending = [PendingSource {
        id: "tool-evidence",
        name: "read",
        output: "Synthetic observation",
        is_error: false,
        agent_role: "main",
        created_at_ms: now_ms().unwrap() as i64 + 1,
    }];
    let context = ToolContext {
        references: Some(&owner),
        pending: &pending,
        ..tests::context(&[])
    };
    let link = json!({"id":id,"expected_revision":2,"patch":{"surface_ids":["S1"]},"reason":"Link the observed surface"});
    assert!(execute(&db, &context, tools::DETAILS, &link).is_err());
    assert_eq!(
        db.finding_get("workspace-example", &id)
            .unwrap()
            .unwrap()
            .revision,
        2
    );
    *owner.0.lock().unwrap() = Resolution::Unavailable;
    execute(&db, &context, tools::DETAILS, &link).unwrap();
    execute(
        &db,
        &context,
        COMPLETE,
        &json!({"id":id,"expected_revision":3,"state":"validated"}),
    )
    .unwrap();
    let read = || -> Value {
        serde_json::from_str(&execute(&db, &context, READ, &json!({"id":id})).unwrap()).unwrap()
    };
    assert_eq!(read()["record"]["applicability"], "unavailable");
    *owner.0.lock().unwrap() = Resolution::Available {
        revision: 1,
        sha256: "a".repeat(64),
    };
    assert_eq!(read()["record"]["applicability"], "needs_review");
    assert!(
        execute(
            &db,
            &context,
            COMPLETE,
            &json!({"id":id,"expected_revision":4,"state":"screened"})
        )
        .is_err()
    );
    execute(&db,&context,tools::VALIDATION,&json!({"id":id,"expected_revision":4,"patch":{"validation_result":"Rechecked synthetic target"},"reason":"Recheck available surface"})).unwrap();
    execute(
        &db,
        &context,
        COMPLETE,
        &json!({"id":id,"expected_revision":5,"state":"validated"}),
    )
    .unwrap();
    assert_eq!(read()["record"]["applicability"], "current");
    *owner.0.lock().unwrap() = Resolution::Available {
        revision: 2,
        sha256: "b".repeat(64),
    };
    assert_eq!(read()["record"]["applicability"], "needs_review");
    *owner.0.lock().unwrap() = Resolution::Unavailable;
    assert_eq!(read()["record"]["applicability"], "unavailable");
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn report_binds_artifacts_and_records_the_submitted_revision() {
    for resolution in [
        Resolution::Unavailable,
        Resolution::Available {
            revision: 1,
            sha256: "a".repeat(64),
        },
    ] {
        let (root, db, id) = tests::evidence_fixture();
        let owner = Owner(Mutex::new(resolution.clone()));
        let pending = [PendingSource {
            id: "tool-evidence",
            name: "read",
            output: "Synthetic observation",
            is_error: false,
            agent_role: "main",
            created_at_ms: now_ms().unwrap() as i64 + 1,
        }];
        let context = ToolContext {
            references: Some(&owner),
            pending: &pending,
            ..tests::context(&[])
        };
        execute(
            &db,
            &context,
            COMPLETE,
            &json!({"id":id,"expected_revision":2,"state":"validated"}),
        )
        .unwrap();
        execute(&db,&context,tools::DETAILS,&json!({"id":id,"expected_revision":3,"reason":"Record synthetic context","patch":{
            "root_cause":{"summary":"Synthetic root cause","evidence_refs":[]},
            "attack_path":{"summary":"Synthetic path","assumptions":[],"evidence_refs":[],"limitations":[],"preconditions":[],"likelihood_description":"Example likelihood","impact_description":"Example impact","steps":[],"reachability":{"summary":"Synthetic reach","attacker_role":"Example role","entrypoint":"Example entry","source":"Example source","sink":"Example sink"}}
        }})).unwrap();
        let check = json!({"passed":true,"method":"Synthetic review","conclusion":"Supported within the example"});
        execute(&db,&context,tools::SCREENING,&json!({"id":id,"expected_revision":4,"reason":"Screen synthetic claim","patch":{"validation_review":check,"known_issue_review":check,"scope_review":check,"impact_score":1,"reachability_score":1}})).unwrap();
        execute(
            &db,
            &context,
            COMPLETE,
            &json!({"id":id,"expected_revision":5,"state":"screened"}),
        )
        .unwrap();
        execute(&db,&context,tools::REPORT,&json!({"id":id,"expected_revision":6,"reason":"Prepare example report","patch":{"poc_steps":"Run synthetic example","poc_result":"Synthetic result","poc_portability_notes":"Synthetic inputs only","poc_artifact_refs":["artifact:example-proof"],"evidence_refs":[{"kind":"artifact","reference":"artifact:example-proof"}],"report_reference":"https://example.test/report"}})).unwrap();
        *owner.0.lock().unwrap() = Resolution::Missing;
        assert!(
            execute(
                &db,
                &context,
                COMPLETE,
                &json!({"id":id,"expected_revision":7,"state":"reported"})
            )
            .is_err()
        );
        *owner.0.lock().unwrap() = resolution.clone();
        execute(
            &db,
            &context,
            COMPLETE,
            &json!({"id":id,"expected_revision":7,"state":"reported"}),
        )
        .unwrap();
        let record = db.finding_get("workspace-example", &id).unwrap().unwrap();
        let report = record.state.reported.unwrap();
        assert_eq!(report.submitted_revision, Some(8));
        assert_eq!(report.artifact_bindings[0].resolution, resolution);
        execute(&db,&context,tools::REPORT,&json!({"id":id,"expected_revision":8,"reason":"Revise report draft","patch":{"poc_result":"Revised synthetic result"}})).unwrap();
        let record = db.finding_get("workspace-example", &id).unwrap().unwrap();
        assert!(record.state.reported.unwrap().submitted_revision.is_none());
        let page = db
            .finding_get_page("workspace-example", &id, Some(0))
            .unwrap()
            .unwrap();
        assert!(
            page.record.history[0]
                .before_json
                .contains("submitted_revision\":8")
        );
        execute(
            &db,
            &context,
            REJECT,
            &json!({"id":id,"expected_revision":9,"reason":"Reconsider the synthetic report"}),
        )
        .unwrap();
        execute(
            &db,
            &context,
            REOPEN,
            &json!({"id":id,"expected_revision":10,"reason":"New synthetic information"}),
        )
        .unwrap();
        *owner.0.lock().unwrap() = Resolution::Missing;
        execute(&db,&context,tools::CANDIDATE,&json!({"id":id,"expected_revision":11,"reason":"Explore a revised hypothesis","patch":{"hypothesis":"Revised synthetic claim"}})).unwrap();
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
