use super::*;
use beale_contracts::swarm::tool_receipts::{
    Field, Request as ReadRequest, Response as ReadResponse,
};

fn selection(agent: &str) -> ReadRequest {
    serde_json::from_value(json!({"agent_id":agent})).unwrap()
}
fn record(f: &Fixture, assignment: &Assignment, index: usize) {
    let operation = format!("receipt-example-{index}");
    let action = Request::CallTool(Operation {
        context: OperationContext { lease: assignment.lease.clone(), operation_id: operation.clone(), config_revision: assignment.config_revision },
        payload: beale_contracts::agent_state::PendingCall::new(beale_contracts::inference::InferenceCall {
            id: operation.clone(), name: "write".into(),
            arguments: json!({"path":"reports/example.txt","content":"Synthetic request with example-secret-value and 界"}).to_string(),
        }),
    });
    let response = Response::ToolResult(ToolResult {
        model_output: "Tool denied by review: synthetic scope exclusion; example-secret-value; 界"
            .into(),
        is_error: true,
        review_unavailable: false,
        committed_operations: vec![operation.clone()],
    });
    f.service.db.with_connection(|db| {
        db.execute("INSERT INTO runner_operations(assignment_id,id,attempt,kind,fingerprint,state,request,response,started_at_ms,finished_at_ms) VALUES(?1,?2,0,'call_tool','example','committed',?3,?4,100,200)",params![assignment.lease.assignment_id,operation,serde_json::to_string(&action)?,serde_json::to_string(&response)?])?;
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn receipt_reads_page_exact_actions_and_denials_without_mutating_or_reauthorizing() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "child-receipt-example");
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.assignment_id);
    for index in 0..7 {
        record(&f, &assignment, index);
    }
    let redactor = beale_tools::Redactor::new(["example-secret-value".into()]);
    let before = f
        .service
        .db
        .with_connection(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM runner_operations", [], |r| {
                    r.get::<_, i64>(0)
                })?,
            )
        })
        .unwrap();
    let ReadResponse::List {
        receipts,
        next_before_operation_id,
        ..
    } = f
        .service
        .read_tool_receipts(&f.root, selection(&child.id), &redactor)
        .unwrap()
    else {
        panic!("expected list");
    };
    assert_eq!(receipts.len(), 5);
    assert!(
        receipts
            .iter()
            .all(|r| r.is_error && !r.review_unavailable && r.tool == "write")
    );
    let mut older = selection(&child.id);
    older.before_operation_id = next_before_operation_id;
    let ReadResponse::List {
        receipts: older,
        next_before_operation_id,
        ..
    } = f
        .service
        .read_tool_receipts(&f.root, older, &redactor)
        .unwrap()
    else {
        panic!("expected list");
    };
    assert_eq!(older.len(), 2);
    assert!(next_before_operation_id.is_none());
    for field in [Field::Arguments, Field::Output] {
        let mut request = selection(&child.id);
        request.operation_id = Some(receipts[0].operation_id.clone());
        request.field = field;
        request.limit = 16;
        let mut full = String::new();
        loop {
            let ReadResponse::Read {
                text,
                next_offset,
                receipt,
                ..
            } = f
                .service
                .read_tool_receipts(&f.root, request.clone(), &redactor)
                .unwrap()
            else {
                panic!("expected read");
            };
            assert!(receipt.is_error);
            full.push_str(&text);
            match next_offset {
                Some(next) => request.offset = next,
                None => break,
            }
        }
        assert!(!full.contains("example-secret-value"));
        assert!(full.contains(beale_tools::redact::REDACTED));
        assert!(full.contains('界'));
        if field == Field::Output {
            assert!(full.starts_with("Tool denied by review:"));
        } else {
            assert_eq!(
                serde_json::from_str::<Value>(&full).unwrap()["path"],
                "reports/example.txt"
            );
        }
    }
    let after = f
        .service
        .db
        .with_connection(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM runner_operations", [], |r| {
                    r.get::<_, i64>(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(before, after);
    assert_eq!(f.assignment(&child.assignment_id), assignment);
}

#[tokio::test]
async fn receipts_never_cross_lineage_workspace_or_live_assignment_boundaries() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "child-scope-example");
    let sibling = f.child(&f.root, "sibling-scope-example");
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.assignment_id);
    record(&f, &assignment, 0);
    let redactor = beale_tools::Redactor::default();
    assert!(
        f.service
            .read_tool_receipts(&assignment, selection(&sibling.id), &redactor)
            .is_err()
    );
    assert!(
        f.service
            .read_tool_receipts(&assignment, selection(&f.root.agent_id), &redactor)
            .is_err()
    );
    let mut forged = f.root.clone();
    forged.workspace_id = "workspace-other-example".into();
    assert!(
        f.service
            .read_tool_receipts(&forged, selection(&child.id), &redactor)
            .is_err()
    );
    forged = f.root.clone();
    forged.lease.epoch += 1;
    assert!(
        f.service
            .read_tool_receipts(&forged, selection(&child.id), &redactor)
            .is_err()
    );
    let mut request = selection(&child.id);
    request.operation_id = Some("missing-operation-example".into());
    assert!(
        f.service
            .read_tool_receipts(&f.root, request.clone(), &redactor)
            .unwrap_err()
            .is::<beale_contracts::tool_error::ToolError>()
    );
    request.operation_id = Some("receipt-example-0".into());
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_operations SET state='reviewing' WHERE assignment_id=?1",
                [&child.assignment_id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.service
            .read_tool_receipts(&f.root, request, &redactor)
            .is_err()
    );
}

#[tokio::test]
async fn review_history_uses_only_recent_successful_calls_from_the_exact_assignment() {
    let f = Fixture::new().await;
    let child = f.child(&f.root, "review-child-example");
    let sibling = f.child(&f.root, "review-sibling-example");
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.assignment_id);
    let other = f.assignment(&sibling.assignment_id);
    for index in 0..7 {
        record(&f, &assignment, index);
    }
    record(&f, &other, 0);
    f.service.db.with_connection(|db| {
        db.execute("UPDATE runner_operations SET response=json_set(response,'$.payload.is_error',json('false'),'$.payload.model_output','Synthetic completed operation: example-secret-value; 界')",[])?;
        db.execute("UPDATE runner_operations SET response=json_set(response,'$.payload.is_error',json('true')) WHERE assignment_id=?1 AND id='receipt-example-5'",[&child.assignment_id])?;
        db.execute("UPDATE runner_operations SET state='reviewing' WHERE assignment_id=?1 AND id='receipt-example-6'",[&child.assignment_id])?;
        Ok(())
    }).unwrap();
    let redactor = beale_tools::Redactor::new(["example-secret-value".into()]);
    let history = f
        .service
        .journal
        .recent_review_calls(&assignment, &redactor)
        .unwrap();
    assert_eq!(
        history
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        [
            "receipt-example-1",
            "receipt-example-2",
            "receipt-example-3",
            "receipt-example-4"
        ]
    );
    assert!(history.iter().all(|row| !row.is_error
        && row.agent_role == assignment.role
        && !row.arguments.contains("example-secret-value")
        && !row.output.contains("example-secret-value")));
    let mut forged = assignment;
    forged.session_id = "session-other-example".into();
    assert!(
        f.service
            .journal
            .recent_review_calls(&forged, &redactor)
            .is_err()
    );
}
