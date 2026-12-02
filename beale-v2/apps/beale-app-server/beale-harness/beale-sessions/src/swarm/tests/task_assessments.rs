use super::*;
use beale_swarm::{store::ManualTask, tasks::TaskStore};
fn current(f: &Fixture, id: &str) -> Task {
    TaskStore::open(f.service.db.clone())
        .unwrap()
        .get(&f.root.workspace_id, id)
        .unwrap()
}
fn assessments(f: &Fixture) -> Vec<Task> {
    TaskStore::open(f.service.db.clone())
        .unwrap()
        .list(&f.root.workspace_id, "", 200)
        .unwrap()
        .into_iter()
        .filter(|t| matches!(t.origin, Origin::Assessment { .. }))
        .collect()
}
async fn completed_source(f: &Fixture) -> (Task, ManualTask) {
    let request = operator_request(f, "assessment-source", Priority::Normal);
    let task = f.service.store.submit_task(&request).unwrap().task;
    let job = prepare_manual(f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    (current(f, &task.id), job)
}
fn decision(source: &Task, kind: DecisionKind) -> DecideTask {
    DecideTask {
        task_id: source.id.clone(),
        expected_revision: source.revision,
        decision: kind,
        reason: "Synthetic evidence supports the recorded condition.".into(),
        evidence_refs: vec!["artifact:example-evidence".into()],
    }
}
#[tokio::test]
async fn assessment_task_is_durable_capacity_queued_and_completes_without_recursion() {
    let f = Fixture::with_limit(1).await;
    let _app = router(&f);
    f.complete(&f.root.lease.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let (source, source_job) = completed_source(&f).await;
    assert_eq!(source.status, TaskStatus::Blocked);
    assert!(f.service.store.active().unwrap().is_empty());
    let review = assessments(&f).pop().unwrap();
    assert_eq!(
        review.origin,
        Origin::Assessment {
            task_id: source.id.clone(),
            attempt_id: source_job.attempt_id.clone()
        }
    );
    assert_eq!(review.spec.priority, source.spec.priority);
    assert_eq!(review.spec.purpose, source.spec.purpose);
    assert!(review.spec.depends_on.is_empty()); // Must not wait for its own source's decision.
    assert!(review.spec.instructions.contains(&source_job.attempt_id));
    let blocker = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "assessment-blocker",
            Priority::Urgent,
        ))
        .unwrap()
        .task;
    let blocker_job = prepare_manual(&f, &blocker);
    let review_job = prepare_manual(&f, &review);
    let restarted = restart_manual(&f);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(current(&f, &blocker.id).status, TaskStatus::Running);
    assert_eq!(current(&f, &review.id).status, TaskStatus::Queued);
    assert!(restarted.get(&review_job.run_id).is_err());
    assert_eq!(assessments(&f).len(), 1);
    f.complete(&blocker_job.run_id, Ending::Interrupted);
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(current(&f, &review.id).status, TaskStatus::Running);
    let assignment = f.assignment(&review_job.run_id);
    let request = decision(&current(&f, &source.id), DecisionKind::Complete);
    let first = restarted
        .tool(
            &assignment,
            "assessment-decision",
            beale_swarm::TASK_DECIDE,
            serde_json::to_value(&request).unwrap(),
        )
        .unwrap();
    assert_eq!(
        restarted
            .tool(
                &assignment,
                "assessment-decision",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(&request).unwrap()
            )
            .unwrap(),
        first
    );
    f.complete(&review_job.run_id, Ending::Answer);
    restart_manual(&f).tick().await.unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &source.id).status, TaskStatus::Completed);
    assert_eq!(current(&f, &review.id).status, TaskStatus::Completed);
    assert_eq!(assessments(&f).len(), 1);
    assert!(
        f.service
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .is_empty()
    );
}
#[tokio::test]
async fn assessment_task_without_decision_fails_and_can_requeue_without_assessing_itself() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let (source, _) = completed_source(&f).await;
    let review = assessments(&f).pop().unwrap();
    let job = prepare_manual(&f, &review);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let wrong = decision(&current(&f, &review.id), DecisionKind::Invalidate);
    assert!(
        f.service
            .tool(
                &f.assignment(&job.run_id),
                "assessment-self",
                beale_swarm::TASK_DECIDE,
                serde_json::to_value(wrong).unwrap()
            )
            .is_err()
    );
    f.complete(&job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert_eq!(current(&f, &source.id).status, TaskStatus::Blocked);
    let failed = current(&f, &review.id);
    assert_eq!(failed.status, TaskStatus::Failed);
    assert_eq!(assessments(&f).len(), 1);
    f.service
        .requeue_task(&client::requeue::Request {
            version: client::VERSION,
            workspace_id: failed.workspace_id.clone(),
            task_id: failed.id.clone(),
            operation_id: "assessment-retry".into(),
            expected_revision: failed.revision,
        })
        .await
        .unwrap();
    let fresh = prepare_manual(&f, &current(&f, &review.id));
    assert_ne!(fresh.run_id, job.run_id);
    restart_manual(&f).tick().await.unwrap();
    restart_manual(&f).tick().await.unwrap();
    let request = decision(&current(&f, &source.id), DecisionKind::Invalidate);
    f.service
        .tool(
            &f.assignment(&fresh.run_id),
            "assessment-invalidate",
            beale_swarm::TASK_DECIDE,
            serde_json::to_value(request).unwrap(),
        )
        .unwrap();
    f.complete(&fresh.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert_eq!(current(&f, &source.id).status, TaskStatus::Invalidated);
    assert_eq!(current(&f, &review.id).status, TaskStatus::Completed);
    assert_eq!(assessments(&f).len(), 1);
    assert_eq!(
        TaskStore::open(f.service.db.clone())
            .unwrap()
            .attempts(&source.workspace_id, &review.id)
            .unwrap()
            .len(),
        2
    );
}
#[tokio::test]
async fn assessment_task_retains_remote_cluster_and_is_retired_when_resolved_elsewhere() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    let mut request = operator_request(&f, "assessment-remote", Priority::High);
    request.spec.purpose = Purpose::Validation;
    request.cluster_id = Some(cluster.id);
    let task = f.service.store.submit_task(&request).unwrap().task;
    let source_job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&source_job.run_id, Ending::Answer);
    f.service.tick().await.unwrap();
    let review = assessments(&f).pop().unwrap();
    let job = prepare_manual(&f, &review);
    assert_eq!(job.cluster_id, Some(cluster.id));
    assert_eq!(job.task.spec.purpose, Purpose::Validation);
    let request = decision(&current(&f, &task.id), DecisionKind::Complete);
    f.service
        .tool(
            &f.root,
            "assessment-other-agent",
            beale_swarm::TASK_DECIDE,
            serde_json::to_value(request).unwrap(),
        )
        .unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &review.id).status, TaskStatus::Cancelled);
    assert!(f.service.get(&job.run_id).is_err());
    assert!(
        f.service
            .store
            .pending_manual_tasks(crate::runner::now())
            .unwrap()
            .is_empty()
    );
    assert_eq!(assessments(&f).len(), 1);
}
#[tokio::test]
async fn assessment_task_creation_rolls_back_and_reconciles_after_restart_and_upgrade() {
    let f = Fixture::new().await;
    let _app = router(&f);
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "assessment-rollback",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.service.db.with_connection(|db| {db.execute_batch("CREATE TRIGGER fail_example_assessment BEFORE INSERT ON swarm_manual_tasks BEGIN SELECT RAISE(ABORT,'synthetic scheduling interruption'); END;")?;Ok(())}).unwrap();
    f.complete(&job.run_id, Ending::Answer);
    assert!(f.service.tick().await.is_err());
    assert_eq!(current(&f, &task.id).status, TaskStatus::Blocked);
    assert!(assessments(&f).is_empty());
    f.service.db.with_connection(|db| {assert_eq!(db.query_row("SELECT count(*) FROM swarm_task_assessments",[],|r|r.get::<_,i64>(0))?,0);db.execute_batch("DROP TRIGGER fail_example_assessment; DROP TABLE swarm_task_assessments; UPDATE schema_versions SET version=9 WHERE owner='beale-swarm';")?;Ok(())}).unwrap();
    let restarted = restart_manual(&f);
    assert_eq!(
        restarted
            .db
            .schema_version(beale_swarm::FEATURE_ID)
            .unwrap(),
        12
    );
    restarted.tick().await.unwrap();
    restarted.tick().await.unwrap();
    assert_eq!(assessments(&f).len(), 1);
    let review = assessments(&f).pop().unwrap();
    let pending = restarted
        .store
        .pending_manual_tasks(crate::runner::now())
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task.id, review.id);
}
#[tokio::test]
async fn assessment_task_is_not_created_for_failed_cancelled_or_uncertain_work() {
    let f = Fixture::new().await;
    let _app = router(&f);
    for (operation, ending) in [
        ("assessment-failed", Ending::Interrupted),
        ("assessment-stopped", Ending::Stopped),
    ] {
        let task = f
            .service
            .store
            .submit_task(&operator_request(&f, operation, Priority::Normal))
            .unwrap()
            .task;
        let job = prepare_manual(&f, &task);
        f.service.tick().await.unwrap();
        f.service.tick().await.unwrap();
        f.complete(&job.run_id, ending);
        f.service.tick().await.unwrap();
    }
    let task = f
        .service
        .store
        .submit_task(&operator_request(
            &f,
            "assessment-uncertain",
            Priority::Normal,
        ))
        .unwrap()
        .task;
    let job = prepare_manual(&f, &task);
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let mut assignment = f.assignment(&job.run_id);
    assignment.lease_expires_at_ms = 1;
    f.service
        .db
        .with_connection(|db| {
            db.execute(
                "UPDATE runner_assignments SET document=?2 WHERE id=?1",
                params![job.run_id, serde_json::to_string(&assignment)?],
            )?;
            Ok(())
        })
        .unwrap();
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &task.id).status, TaskStatus::Blocked);
    assert!(assessments(&f).is_empty());
}

#[tokio::test]
async fn assessment_task_inherits_session_compute_and_unblocks_dependents_after_decision() {
    use beale_contracts::compute::Selection;
    let f = Fixture::new().await;
    let _app = router(&f);
    let cluster = remote_cluster(&f);
    f.service
        .db
        .with_connection(|db| {
            beale_storage::compute::insert_session_selection(
                db,
                &f.root.session_id,
                &Selection::for_purpose(Some(cluster.id), Purpose::Validation),
            )
        })
        .unwrap();
    let source = tasks::create(&f, "assessment-inherited", Priority::High, vec![]);
    let dependent = tasks::create(
        &f,
        "assessment-dependent",
        Priority::Urgent,
        vec![source.id.clone()],
    );
    let first = tasks::enqueue(&f, &source, "assessment-source-admit");
    let next = tasks::enqueue(&f, &dependent, "assessment-dependent-admit");
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    f.complete(&first.agent.assignment_id, Ending::Answer);
    f.service.tick().await.unwrap();
    assert_eq!(current(&f, &dependent.id).status, TaskStatus::Blocked);
    let review = assessments(&f).pop().unwrap();
    let job = prepare_manual(&f, &review);
    assert_eq!(job.cluster_id, Some(cluster.id));
    f.service.tick().await.unwrap();
    f.service.tick().await.unwrap();
    let request = decision(&current(&f, &source.id), DecisionKind::Complete);
    f.service
        .tool(
            &f.assignment(&job.run_id),
            "assessment-dependency-decision",
            beale_swarm::TASK_DECIDE,
            serde_json::to_value(request).unwrap(),
        )
        .unwrap();
    f.complete(&job.run_id, Ending::Answer);
    restart_manual(&f).tick().await.unwrap();
    assert_eq!(current(&f, &dependent.id).status, TaskStatus::Running);
    assert_eq!(placed_host(&f, &next.agent.assignment_id), "remote-example");
    assert_eq!(assessments(&f).len(), 1);
    // Neither the model schema nor the general creation API can opt out of assessment.
    assert!(
        TaskStore::open(f.service.db.clone())
            .unwrap()
            .create(
                &source.workspace_id,
                "assessment-forged",
                review.origin.clone(),
                source.spec.clone()
            )
            .is_err()
    );
}
