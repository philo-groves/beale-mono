use super::*;

#[tokio::test]
async fn held_assignments_keep_coordination_but_cannot_route_around_execution_pause() {
    let mut f = Fixture::new().await;
    f.root.features.push(FeatureBinding {
        id: beale_swarm::FEATURE_ID.into(),
        guidance: String::new(),
        subagents: true,
    });
    let child = f.child(&f.root, "held-child-example");
    let other = f.child(&f.root, "other-child-example");
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let mut worker = f.assignment(&child.assignment_id);
    worker.features.clear();
    let cursor = f.service.hold_cursor(&worker).unwrap();
    let hold=f.service.tool(&f.root,"create-hold-example",swarm::holds::TOOL,json!({"action":"create","agent_id":child.id,"reason":"Synthetic reconciliation pause"})).unwrap();
    let hold_id = hold["hold"]["id"].as_str().unwrap();
    let wake = f.service.hold_wake(&worker, &cursor).unwrap().unwrap();
    assert_eq!(wake["event"], "hold_changed");
    assert_eq!(wake["change"], "created");
    for tool in [
        "write",
        "bash",
        "findings_create",
        swarm::artifacts::BROWSE,
        swarm::artifacts::PUBLISH,
        "plugin-example",
        beale_swarm::DELEGATE,
    ] {
        assert!(
            f.service
                .check_hold_action(&worker, tool, &json!({}))
                .unwrap_err()
                .to_string()
                .contains("Coordination hold active")
        );
    }
    for tool in [
        beale_swarm::STATUS,
        beale_swarm::BOARD_READ,
        beale_swarm::BOARD_POST,
        swarm::holds::TOOL,
        swarm::tool_receipts::TOOL,
        beale_contracts::questions::TOOL,
    ] {
        f.service
            .check_hold_action(&worker, tool, &json!({}))
            .unwrap();
    }
    f.service
        .check_hold_action(
            &worker,
            swarm::sleep::TOOL,
            &json!({"reason":"Waiting on recorded owner","duration_seconds":60}),
        )
        .unwrap();
    assert!(f.service.check_hold_action(&worker,swarm::sleep::TOOL,&json!({"reason":"Has pending effects","duration_seconds":60,"pending_commands":[{"command":"echo synthetic"}]})).is_err());
    let status = f
        .service
        .read_status(&f.root, json!({"agent_id":child.id}), &Default::default())
        .unwrap();
    assert_eq!(status["agents"][0]["holds"]["count"], 1);
    assert_eq!(
        status["agents"][0]["holds"]["holds"][0]["owner_agent_id"],
        f.root.agent_id
    );
    f.service.tool(&worker,"ack-hold-example",swarm::holds::TOOL,json!({"action":"acknowledge","hold_id":hold_id,"expected_revision":1,"note":"Received"})).unwrap();
    assert!(f.service.hold_wake(&worker, &cursor).unwrap().is_none());
    let other_cursor = f.service.hold_cursor(&worker).unwrap();
    f.service
        .tool(
            &f.root,
            "unrelated-hold-example",
            swarm::holds::TOOL,
            json!({"action":"create","agent_id":other.id,"reason":"Independent pause"}),
        )
        .unwrap();
    assert!(
        f.service
            .hold_wake(&worker, &other_cursor)
            .unwrap()
            .is_none()
    );
    f.service.tool(&f.root,"release-hold-example",swarm::holds::TOOL,json!({"action":"release","hold_id":hold_id,"expected_revision":1,"note":"Coordination reconciled"})).unwrap();
    assert_eq!(
        f.service.hold_wake(&worker, &cursor).unwrap().unwrap()["change"],
        "released"
    );
    f.service
        .check_hold_action(&worker, "write", &json!({}))
        .unwrap();
    // A fabricated provenance reference is not accepted as a receipt.
    assert!(f.service.tool(&f.root,"bad-source-example",swarm::holds::TOOL,json!({"action":"create","agent_id":child.id,"reason":"Synthetic reference","source":{"agent_id":child.id,"operation_id":"absent-receipt-example"}})).is_err());
}
