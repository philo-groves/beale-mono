use super::*;
use beale_contracts::swarm::artifacts::{self as artifact, client as wire};

pub(super) fn publish(
    f: &Fixture,
    assignment: &Assignment,
    operation: &str,
    commit: bool,
) -> Option<artifact::Artifact> {
    use beale_swarm::artifacts::{Outcome, Started, Store};
    let store = Store::open(f.service.db.clone()).unwrap();
    let provenance = store.provenance(assignment, operation).unwrap();
    let Started::Transfer(t)=store.start(provenance,artifact::PUBLISH,json!({"path":"output/example.txt","name":"Example output","description":"Synthetic evidence"}),&f.path,1).unwrap() else {panic!()};
    let rpc = |command| {
        store
            .rpc(
                &assignment.workspace_id,
                &assignment.lease.assignment_id,
                artifact::Rpc {
                    transfer_id: t.id.clone(),
                    command,
                },
            )
            .unwrap()
    };
    rpc(artifact::Command::Entry {
        index: 0,
        entry: artifact::Entry {
            path: String::new(),
            directory: false,
            size: 7,
            sha256: "50d858e0985ecc7f60418aaf0cc5ab587f42c2570a884095a9e8ccacd0f6545c".into(),
            executable: false,
        },
    });
    rpc(artifact::Command::Seal { count: 1 });
    rpc(artifact::Command::Write {
        index: 0,
        offset: 0,
        bytes: b"example".to_vec(),
    });
    if !commit {
        return None;
    }
    let Outcome::Committed { value, .. } = rpc(artifact::Command::Commit) else {
        panic!()
    };
    Some(serde_json::from_value(value["artifact"].clone()).unwrap())
}
async fn post(app: &Router, path: &str, value: impl serde::Serialize) -> axum::response::Response {
    send_to(
        app,
        path,
        serde_json::to_value(value).unwrap(),
        "example-control-token",
    )
    .await
}
#[tokio::test]
async fn task_artifacts_are_published_only_paginated_and_owned_by_nearest_attempt() {
    let f = Fixture::new().await;
    let app = router(&f);
    let task = tasks::create(&f, "task", Priority::Normal, vec![]);
    let admission = tasks::enqueue(&f, &task, "queue");
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&admission.agent.assignment_id);
    publish(&f, &assignment, "unfinished", false);
    let child = f.child(&assignment, "delegate");
    f.service.tick().await.unwrap();
    let child_assignment = f.assignment(&child.assignment_id);
    for n in 0..=wire::LIMIT {
        publish(&f, &child_assignment, &format!("publish-{n}"), true);
    }
    let mut q = wire::List {
        version: wire::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id.clone(),
        after: String::new(),
    };
    let response = post(&app, wire::LIST_PATH, &q).await;
    assert_eq!(response.status(), StatusCode::OK);
    let page: wire::Listed = serde_json::from_slice(
        &to_bytes(response.into_body(), wire::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    page.validate(&q).unwrap();
    assert_eq!(page.items.len(), wire::LIMIT);
    let item = &page.items[0];
    assert_eq!(item.artifact.provenance.agent_id, child.id);
    assert_eq!(
        item.artifact.provenance.attempt_id.as_deref(),
        Some(admission.attempt.id.as_str())
    );
    q.after = page.next.unwrap();
    let response = post(&app, wire::LIST_PATH, &q).await;
    let page: wire::Listed = serde_json::from_slice(
        &to_bytes(response.into_body(), wire::MAX_BYTES)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(page.items.len(), 1);
    assert!(page.next.is_none());
    let selection = item.selection();
    let manifest = post(
        &app,
        wire::MANIFEST_PATH,
        wire::Manifest {
            selection: selection.clone(),
            offset: 0,
        },
    )
    .await;
    assert_eq!(manifest.status(), StatusCode::OK);
    let mut read = wire::Read {
        selection,
        index: 0,
        offset: 2,
        length: 3,
    };
    let response = post(&app, wire::READ_PATH, &read).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        &to_bytes(response.into_body(), 10).await.unwrap()[..],
        b"amp"
    );
    read.length = artifact::CHUNK_BYTES as u32 + 1;
    assert_eq!(
        post(&app, wire::READ_PATH, &read).await.status(),
        StatusCode::BAD_REQUEST
    );
    read.length = 3;
    let foreign = tasks::create(&f, "other-task", Priority::Normal, vec![]);
    read.selection.task_id = foreign.id;
    assert_eq!(
        post(&app, wire::READ_PATH, &read).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send_to(
            &app,
            wire::LIST_PATH,
            serde_json::to_value(&q).unwrap(),
            "example-runner-token"
        )
        .await
        .status(),
        StatusCode::UNAUTHORIZED
    );
    f.service
        .db
        .set_feature_enabled(beale_swarm::FEATURE_ID, false)
        .unwrap();
    assert_ne!(
        post(&app, wire::LIST_PATH, &q).await.status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn accepted_artifacts_survive_agent_completion_and_follow_their_own_task() {
    let f = Fixture::new().await;
    let app = router(&f);
    let task = tasks::create(&f, "parent-task", Priority::Normal, vec![]);
    let parent = tasks::enqueue(&f, &task, "parent-queue");
    f.service.tick().await.unwrap();
    let parent_assignment = f.assignment(&parent.agent.assignment_id);
    let child_task = tasks::create(&f, "child-task", Priority::Normal, vec![]);
    let child = f
        .service
        .queue_task(
            &parent.attempt.run_id,
            &parent_assignment.agent_id,
            "child-queue",
            &QueueTask {
                task_id: child_task.id.clone(),
                expected_revision: child_task.revision,
                role: "worker".into(),
            },
        )
        .unwrap();
    f.service.tick().await.unwrap();
    let assignment = f.assignment(&child.agent.assignment_id);
    let artifact = publish(&f, &assignment, "child-output", true).unwrap();
    assert_eq!(
        artifact.provenance.task_id.as_deref(),
        Some(child_task.id.as_str())
    );
    f.complete(&assignment.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let store = beale_swarm::artifacts::Store::open(f.service.db.clone()).unwrap();
    let mut q = wire::List {
        version: wire::VERSION,
        workspace_id: task.workspace_id.clone(),
        task_id: task.id,
        after: String::new(),
    };
    assert!(store.task_artifacts(&q).unwrap().items.is_empty());
    q.task_id = child_task.id;
    let item = store.task_artifacts(&q).unwrap().items.remove(0);
    assert_eq!(item.artifact.id, artifact.id);
    let read = wire::Read {
        selection: item.selection(),
        index: 0,
        offset: 0,
        length: 7,
    };
    assert_eq!(
        post(&app, wire::READ_PATH, &read).await.status(),
        StatusCode::OK
    );
    f.service.db.replace_workspaces(&[]).unwrap();
    assert_ne!(
        post(&app, wire::READ_PATH, &read).await.status(),
        StatusCode::OK
    );
}
