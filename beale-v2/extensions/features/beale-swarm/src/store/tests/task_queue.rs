use super::*;
use crate::tasks::TaskStore;
use beale_contracts::swarm::tasks::*;

fn plan(f: &Fixture) -> (TaskStore, Task, QueueTask) {
    let tasks = TaskStore::open(f.store.db.clone()).unwrap();
    let task = tasks
        .create(
            "workspace-example",
            "create",
            Origin::Operator,
            TaskSpec {
                description: "Inspect synthetic fixture".into(),
                instructions: "Inspect the example input.".into(),
                invalidation_condition: "The fixture is removed.".into(),
                completion_criteria: "Record the inspection result.".into(),
                priority: Priority::Normal,
                purpose: beale_contracts::runner::Purpose::Discovery,
                depends_on: vec![],
            },
        )
        .unwrap();
    let request = QueueTask {
        task_id: task.id.clone(),
        expected_revision: 0,
        role: "worker".into(),
    };
    (tasks, task, request)
}

#[test]
fn queue_failure_rolls_back_task_attempt_agent_and_receipt() {
    let f = Fixture::new();
    f.running("root-example");
    let (tasks, task, request) = plan(&f);
    let before = f.store.get("run-example").unwrap();
    f.store.db.with_connection(|db| {db.execute_batch("CREATE TRIGGER example_queue_fault BEFORE INSERT ON swarm_task_queue_receipts BEGIN SELECT RAISE(ABORT,'synthetic write fault'); END;")?; Ok(())}).unwrap();
    assert!(
        f.store
            .queue_task("run-example", "root-example", "queue", &request)
            .is_err()
    );
    assert_eq!(tasks.get(&task.workspace_id, &task.id).unwrap(), task);
    assert_eq!(f.store.get("run-example").unwrap(), before);
    assert!(
        tasks
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .is_empty()
    );
    f.store
        .db
        .with_connection(|db| {
            let members: i64 =
                db.query_row("SELECT count(*) FROM swarm_members", [], |r| r.get(0))?;
            assert_eq!(members, 1);
            db.execute_batch("DROP TRIGGER example_queue_fault;")?;
            Ok(())
        })
        .unwrap();
    let admitted = f
        .store
        .queue_task("run-example", "root-example", "queue", &request)
        .unwrap();
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    assert_eq!(
        reopened
            .queue_task("run-example", "root-example", "queue", &request)
            .unwrap(),
        admitted
    );
}

#[test]
fn concurrent_queue_operations_cannot_create_competing_agents() {
    let f = Fixture::new();
    f.running("root-example");
    let (tasks, task, request) = plan(&f);
    let mut threads = vec![];
    for index in 0..4 {
        let store = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
        let request = request.clone();
        threads.push(std::thread::spawn(move || {
            store.queue_task(
                "run-example",
                "root-example",
                &format!("queue-{index}"),
                &request,
            )
        }));
    }
    let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(f.store.get("run-example").unwrap().agents.len(), 2);
    assert_eq!(
        tasks.attempts(&task.workspace_id, &task.id).unwrap().len(),
        1
    );
}

#[test]
fn invalidation_write_failure_rolls_back_decision_and_cancellation_together() {
    let f = Fixture::new();
    f.running("root-example");
    let (tasks, task, request) = plan(&f);
    let admitted = f
        .store
        .queue_task("run-example", "root-example", "queue", &request)
        .unwrap();
    let before = f.store.get("run-example").unwrap();
    let request = DecideTask {
        task_id: task.id.clone(),
        expected_revision: admitted.task.revision,
        decision: DecisionKind::Invalidate,
        reason: "The synthetic fixture was removed.".into(),
        evidence_refs: vec![],
    };
    f.store.db.with_connection(|db| { db.execute_batch("CREATE TRIGGER example_decision_fault BEFORE UPDATE ON swarm_runs BEGIN SELECT RAISE(ABORT,'synthetic write fault'); END;")?; Ok(()) }).unwrap();
    assert!(
        f.store
            .decide_task("run-example", "root-example", "decide", &request)
            .is_err()
    );
    assert_eq!(f.store.get("run-example").unwrap(), before);
    assert_eq!(
        tasks.get(&task.workspace_id, &task.id).unwrap(),
        admitted.task
    );
    f.store
        .db
        .with_connection(|db| {
            let count: i64 =
                db.query_row("SELECT count(*) FROM swarm_task_decisions", [], |row| {
                    row.get(0)
                })?;
            assert_eq!(count, 0);
            db.execute_batch("DROP TRIGGER example_decision_fault;")?;
            Ok(())
        })
        .unwrap();
    assert!(
        f.store
            .decide_task("run-example", "root-example", "decide", &request)
            .is_ok()
    );
}

#[test]
fn competing_decisions_cannot_overwrite_assessment_or_actor() {
    let f = Fixture::new();
    f.running("root-example");
    let (tasks, task, _) = plan(&f);
    let mut threads = vec![];
    for index in 0..4 {
        let store = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
        let request = DecideTask {
            task_id: task.id.clone(),
            expected_revision: task.revision,
            decision: DecisionKind::Invalidate,
            reason: format!("Synthetic assessment {index}."),
            evidence_refs: vec![],
        };
        threads.push(std::thread::spawn(move || {
            store.decide_task(
                "run-example",
                "root-example",
                &format!("decide-{index}"),
                &request,
            )
        }));
    }
    let successes: Vec<_> = threads
        .into_iter()
        .filter_map(|thread| thread.join().unwrap().ok())
        .collect();
    assert_eq!(successes.len(), 1);
    assert_eq!(
        tasks.get(&task.workspace_id, &task.id).unwrap(),
        successes[0].task
    );
}

#[test]
fn status_paginates_large_escaped_reports_without_dropping_attempts() {
    let f = Fixture::new();
    f.running("root-example");
    let (tasks, task, mut request) = plan(&f);
    for index in 0..3 {
        request.expected_revision = tasks.get(&task.workspace_id, &task.id).unwrap().revision;
        let admission = f
            .store
            .queue_task(
                "run-example",
                "root-example",
                &format!("queue-{index}"),
                &request,
            )
            .unwrap();
        f.store
            .observe(
                "run-example",
                &admission.agent.id,
                Some(Outcome {
                    ending: Ending::Interrupted,
                    answer: "\u{1}".repeat(MAX_RESULT_BYTES),
                }),
                false,
            )
            .unwrap();
        f.store.plan("run-example").unwrap();
    }
    let mut query = TaskQuery {
        task_id: task.id.clone(),
        after_id: String::new(),
        limit: 5,
    };
    let mut ids = std::collections::BTreeSet::new();
    let mut pages = 0;
    loop {
        let page = f.store.task_status(&task.workspace_id, &query).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= 1024 * 1024);
        let TaskObservation::Detail {
            attempts,
            next_after_id,
            ..
        } = page
        else {
            panic!("expected detail")
        };
        for item in attempts {
            assert!(ids.insert(item.attempt.id));
        }
        pages += 1;
        if let Some(cursor) = next_after_id {
            query.after_id = cursor;
        } else {
            break;
        }
    }
    assert_eq!(ids.len(), 3);
    assert_eq!(pages, 2);
}

#[test]
fn sidebar_page_caps_encoded_bytes_and_preserves_counts_and_cursor_progress() {
    use client::sidebar::*;
    let f = Fixture::new();
    let (store, task, _) = plan(&f);
    let mut spec = task.spec.clone();
    spec.description = "\u{1}".repeat(240);
    for index in 0..50 {
        store
            .create(
                "workspace-example",
                &format!("summary-{index}"),
                Origin::Operator,
                spec.clone(),
            )
            .unwrap();
    }
    let mut request = Request {
        version: client::VERSION,
        filter: Filter::Queued,
        after: None,
        limit: 50,
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut pages = 0;
    loop {
        let response = f
            .store
            .task_sidebar(&["workspace-example".into()], &request)
            .unwrap();
        assert_eq!(response.counts.queued, 51);
        assert!(serde_json::to_vec(&response).unwrap().len() <= MAX_BYTES);
        for task in response.tasks {
            assert!(seen.insert(task.id));
        }
        pages += 1;
        if let Some(cursor) = response.next {
            request.after = Some(cursor);
        } else {
            break;
        }
    }
    assert_eq!(seen.len(), 51);
    assert!(pages > 1);
    request.after = None;
    assert_eq!(
        f.store.task_sidebar(&[], &request).unwrap().counts,
        Counts::default()
    );
}
