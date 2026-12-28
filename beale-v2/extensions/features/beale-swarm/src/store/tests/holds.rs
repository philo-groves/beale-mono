use super::*;
use beale_contracts::swarm::holds::{Hold, Request};

fn call(
    f: &Fixture,
    actor: &str,
    op: &str,
    value: serde_json::Value,
) -> anyhow::Result<serde_json::Value> {
    f.store.hold_tool(
        "run-example",
        actor,
        op,
        serde_json::from_value::<Request>(value)?,
        100,
    )
}
fn held(f: &Fixture, agent: &str) -> usize {
    f.store
        .effective_holds(&f.store.get("run-example").unwrap(), agent)
        .unwrap()
        .len()
}
#[test]
fn holds_have_owners_acknowledgements_cas_transfers_and_durable_history() {
    let f = Fixture::new();
    f.running("root-example");
    let owner = f.child("root-example", "owner-example");
    f.running(&owner.id);
    let child = f.child(&owner.id, "held-child-example");
    f.running(&child.id);
    let other = f.child("root-example", "other-example");
    f.running(&other.id);
    let create = serde_json::json!({"action":"create","agent_id":child.id,"reason":"Synthetic evidence needs reconciliation"});
    let result = call(&f, &owner.id, "create-example", create.clone()).unwrap();
    let hold: Hold = serde_json::from_value(result["hold"].clone()).unwrap();
    assert_eq!(hold.owner_agent_id, owner.id);
    assert_eq!(held(&f, &child.id), 1);
    assert_eq!(held(&f, &other.id), 0);
    assert_eq!(
        call(&f, &owner.id, "create-example", create).unwrap(),
        result
    );
    assert!(
        call(
            &f,
            &owner.id,
            "create-example",
            serde_json::json!({"action":"create","agent_id":child.id,"reason":"Changed request"})
        )
        .is_err()
    );
    let ack=call(&f,&child.id,"ack-example",serde_json::json!({"action":"acknowledge","hold_id":hold.id,"expected_revision":1,"note":"Received; preserving the pause"})).unwrap();
    assert_eq!(ack["hold"]["revision"], 1);
    assert_eq!(ack["acknowledged_by_you"], true);
    assert_eq!(held(&f, &child.id), 1);
    for actor in [&child.id, &other.id, "root-example"] {
        assert!(call(&f,actor,"unauthorized-release-example",serde_json::json!({"action":"release","hold_id":hold.id,"expected_revision":1,"note":"Cannot clear another owner's hold"})).is_err());
    }
    assert!(
        call(
            &f,
            &other.id,
            "unrelated-read-example",
            serde_json::json!({"action":"read","hold_id":hold.id})
        )
        .is_err()
    );
    let transfer=call(&f,&owner.id,"transfer-example",serde_json::json!({"action":"transfer","hold_id":hold.id,"expected_revision":1,"new_owner_agent_id":"root-example","note":"Lead owns reconciliation now"})).unwrap();
    assert_eq!(transfer["hold"]["revision"], 2);
    assert_eq!(held(&f, &child.id), 1);
    assert!(call(&f,&owner.id,"stale-release-example",serde_json::json!({"action":"release","hold_id":hold.id,"expected_revision":1,"note":"Stale revision"})).is_err());
    let released=call(&f,"root-example","release-example",serde_json::json!({"action":"release","hold_id":hold.id,"expected_revision":2,"note":"Coordination reconciled; original rules still apply"})).unwrap();
    assert_eq!(released["hold"]["active"], false);
    assert_eq!(released["hold"]["revision"], 3);
    assert_eq!(held(&f, &child.id), 0);
    let history = call(
        &f,
        "root-example",
        "history-example",
        serde_json::json!({"action":"history","hold_id":hold.id}),
    )
    .unwrap();
    assert_eq!(history["events"].as_array().unwrap().len(), 3);
    assert_eq!(history["has_more"], true);
    assert_eq!(history["events"][2]["owner_agent_id"], "root-example");
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    let result = reopened
        .hold_tool(
            "run-example",
            "root-example",
            "reopened-read-example",
            Request::Read { hold_id: hold.id },
            200,
        )
        .unwrap();
    assert_eq!(result, released);
}

#[test]
fn inherited_holds_block_admission_and_new_work_but_never_revive_cancelled_work() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "held-example");
    let other = f.child("root-example", "independent-example");
    let create=call(&f,"root-example","hold-example",serde_json::json!({"action":"create","agent_id":child.id,"reason":"Synthetic branch coordination pause"})).unwrap();
    let hold: Hold = serde_json::from_value(create["hold"].clone()).unwrap();
    let planned = f.store.plan("run-example").unwrap();
    assert!(!planned.contains(&Directive::Dispatch(child.id.clone())));
    assert!(planned.contains(&Directive::Dispatch(other.id.clone())));
    assert_eq!(
        f.store
            .get("run-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Queued
    );
    f.store
        .observe("run-example", &child.id, None, false)
        .unwrap();
    assert!(
        f.store
            .delegate(
                "run-example",
                &child.id,
                "blocked-delegate-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: false,
                    role: "worker".into(),
                    task: "Synthetic work".into()
                }
            )
            .is_err()
    );
    f.store
        .cancel("run-example", "root-example", &child.id)
        .unwrap();
    call(&f,"root-example","release-example",serde_json::json!({"action":"release","hold_id":hold.id,"expected_revision":1,"note":"Release only; cancellation remains"})).unwrap();
    assert!(
        f.store
            .get("run-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .cancel_requested
    );
    assert!(
        !f.store
            .plan("run-example")
            .unwrap()
            .contains(&Directive::Dispatch(child.id))
    );
}

#[test]
fn orphaned_owner_requires_explicit_adoption_and_hold_follows_later_descendants() {
    let f = Fixture::new();
    f.running("root-example");
    let owner = f.child("root-example", "owner-example");
    f.running(&owner.id);
    let child = f.child(&owner.id, "child-example");
    f.running(&child.id);
    let h = call(
        &f,
        &owner.id,
        "create-example",
        serde_json::json!({"action":"create","agent_id":child.id,"reason":"Synthetic pause"}),
    )
    .unwrap()["hold"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    f.store
        .observe("run-example", &owner.id, None, true)
        .unwrap();
    let adoption=call(&f,"root-example","adopt-example",serde_json::json!({"action":"transfer","hold_id":h,"expected_revision":1,"new_owner_agent_id":"root-example","note":"Explicitly adopting unresolved coordination"})).unwrap();
    assert_eq!(adoption["hold"]["active"], true);
    assert_eq!(held(&f, &child.id), 1);
    assert_eq!(
        f.store
            .get("run-example")
            .unwrap()
            .agent(&owner.id)
            .unwrap()
            .status,
        AgentStatus::Uncertain
    );
    // A later recorded descendant inherits the ancestor hold regardless of assignment identity.
    let mut run = f.store.get("run-example").unwrap();
    let mut descendant = run.agent(&child.id).unwrap().clone();
    descendant.id = "later-example".into();
    descendant.parent_id = Some(child.id.clone());
    run.agents.push(descendant);
    assert_eq!(
        f.store.hold_summary(&run, "later-example").unwrap().count,
        1
    );
}
