use super::*;
use beale_contracts::{
    runner::Purpose,
    swarm::{Agent, AgentStatus, FlowId, Run},
};

struct Fixture {
    root: std::path::PathBuf,
    store: TaskStore,
    _cleanup: Cleanup,
}
struct Cleanup(std::path::PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("beale-tasks-example-{}", uuid::Uuid::new_v4()));
        let store = TaskStore::open(HostDatabase::open(&root).unwrap()).unwrap();
        Self {
            _cleanup: Cleanup(root.clone()),
            root,
            store,
        }
    }
    fn create(&self, operation: &str) -> Task {
        self.store
            .create("workspace-example", operation, Origin::Operator, spec())
            .unwrap()
    }
    fn run(&self, id: &str, workspace: &str) {
        let store = crate::Store::open(self.store.db.clone(), Default::default()).unwrap();
        store
            .start(
                Run {
                    schema_version: beale_contracts::swarm::SCHEMA_VERSION,
                    id: id.into(),
                    workspace_id: workspace.into(),
                    session_id: format!("session-{id}"),
                    flow: FlowId::lineage(),
                    revision: 0,
                    root_agent_id: format!("agent-{id}"),
                    agents: vec![Agent {
                        id: format!("agent-{id}"),
                        assignment_id: format!("assignment-{id}"),
                        parent_id: None,
                        role: "lead".into(),
                        task: "Inspect synthetic fixtures".into(),
                        purpose: Purpose::Discovery,
                        allow_subdelegation: true,
                        status: AgentStatus::Queued,
                        cancel_requested: false,
                        outcome: None,
                    }],
                },
                &serde_json::json!({}),
            )
            .unwrap();
    }
    fn insert_attempt(&self, task: &Task, run: &str, status: AttemptStatus) -> Result<()> {
        let attempt = Attempt {
            schema_version: SCHEMA_VERSION,
            id: format!("attempt-{run}"),
            task_id: task.id.clone(),
            task_revision: task.revision,
            spec: task.spec.clone(),
            run_id: run.into(),
            agent_id: format!("agent-{run}"),
            assignment_id: format!("assignment-{run}"),
            status,
            queued_at_ms: 1,
            started_at_ms: None,
            finished_at_ms: None,
            status_reason: None,
        };
        self.store.db.with_connection(|db| {
            db.execute(
                "INSERT INTO swarm_task_attempts VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    attempt.id,
                    task.workspace_id,
                    task.id,
                    attempt.run_id,
                    attempt.agent_id,
                    attempt.assignment_id,
                    serde_json::to_value(status)?.as_str().unwrap(),
                    serde_json::to_string(&attempt)?
                ],
            )?;
            Ok(())
        })
    }
}
fn spec() -> TaskSpec {
    TaskSpec {
        description: "Inspect the synthetic parser".into(),
        instructions: "Inspect the local example fixture.".into(),
        invalidation_condition: "The example fixture is removed.".into(),
        completion_criteria: "Record the inspection result.".into(),
        priority: Priority::Normal,
        purpose: Purpose::Discovery,
        depends_on: vec![],
    }
}

#[test]
fn plans_survive_restart_and_creation_replay_preserves_edits() {
    let f = Fixture::new();
    let task = f.create("create-example");
    let mut revised = task.spec.clone();
    revised.priority = Priority::High;
    let edited = f
        .store
        .edit(&task.workspace_id, &task.id, 0, revised.clone())
        .unwrap();
    assert_eq!(edited.revision, 1);
    assert!(
        f.store
            .edit(&task.workspace_id, &task.id, 0, revised.clone())
            .is_err()
    );
    let reopened = TaskStore::open(HostDatabase::open(&f.root).unwrap()).unwrap();
    assert_eq!(
        reopened
            .create(
                &task.workspace_id,
                "create-example",
                Origin::Operator,
                spec()
            )
            .unwrap(),
        edited
    );
    assert!(
        reopened
            .create(
                &task.workspace_id,
                "create-example",
                Origin::Operator,
                revised
            )
            .is_err()
    );
    assert_eq!(
        reopened.list(&task.workspace_id, "", 20).unwrap(),
        vec![edited]
    );
    assert!(reopened.get("workspace-other", &task.id).is_err());
    assert!(reopened.list("workspace-other", "", 20).unwrap().is_empty());
    assert!(
        reopened
            .attempts(&task.workspace_id, &task.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn dependency_validation_is_workspace_scoped_acyclic_and_atomic() {
    let f = Fixture::new();
    let first = f.create("first");
    let mut second_spec = spec();
    second_spec.depends_on.push(first.id.clone());
    let second = f
        .store
        .create(&first.workspace_id, "second", Origin::Operator, second_spec)
        .unwrap();
    let mut cycle = first.spec.clone();
    cycle.depends_on.push(second.id);
    assert!(
        f.store
            .edit(&first.workspace_id, &first.id, 0, cycle)
            .is_err()
    );
    assert_eq!(f.store.get(&first.workspace_id, &first.id).unwrap(), first);
    let mut invalid = spec();
    invalid.depends_on.push(first.id);
    assert!(
        f.store
            .create("workspace-other", "invalid", Origin::Operator, invalid)
            .is_err()
    );
    assert!(f.store.list("workspace-other", "", 20).unwrap().is_empty());
    // Failed admission did not leave an operation receipt behind.
    f.store
        .create("workspace-other", "invalid", Origin::Operator, spec())
        .unwrap();
}

#[test]
fn active_attempt_is_unique_and_uncertainty_blocks_another_run() {
    let f = Fixture::new();
    let task = f.create("create-example");
    f.run("run-one", &task.workspace_id);
    f.run("run-two", &task.workspace_id);
    f.run("run-other", "workspace-other");
    f.insert_attempt(&task, "run-one", AttemptStatus::Uncertain)
        .unwrap();
    assert!(
        f.insert_attempt(&task, "run-two", AttemptStatus::Queued)
            .is_err()
    );
    assert!(
        f.store
            .edit(&task.workspace_id, &task.id, 0, spec())
            .is_err()
    );
    // A known terminal attempt allows a later run; task identity is retained.
    f.store.db.with_connection(|db| { db.execute("UPDATE swarm_task_attempts SET status='failed',document=json_set(document,'$.status','failed','$.finished_at_ms',2) WHERE id='attempt-run-one'", [])?; Ok(()) }).unwrap();
    assert!(
        f.insert_attempt(&task, "run-other", AttemptStatus::Queued)
            .is_err()
    );
    f.insert_attempt(&task, "run-two", AttemptStatus::Queued)
        .unwrap();
    let attempts = f.store.attempts(&task.workspace_id, &task.id).unwrap();
    assert_eq!(attempts.len(), 2);
    assert_eq!(attempts[0].status, AttemptStatus::Failed);
    assert_eq!(attempts[1].run_id, "run-two");
    assert_eq!(attempts[1].spec, task.spec);
}

#[test]
fn task_origin_cannot_claim_an_agent_in_another_workspace() {
    let f = Fixture::new();
    f.run("run-example", "workspace-example");
    let origin = Origin::Agent {
        run_id: "run-example".into(),
        agent_id: "agent-run-example".into(),
    };
    assert!(
        f.store
            .create("workspace-other", "create", origin.clone(), spec())
            .is_err()
    );
    f.store
        .create("workspace-example", "create", origin, spec())
        .unwrap();
}

#[test]
fn schema_three_upgrade_adds_tasks_without_rewriting_lineage() {
    let root = std::env::temp_dir().join(format!(
        "beale-task-upgrade-example-{}",
        uuid::Uuid::new_v4()
    ));
    let _cleanup = Cleanup(root.clone());
    let db = HostDatabase::open(&root).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &crate::store::MIGRATIONS[..3])
        .unwrap();
    assert_eq!(db.schema_version(crate::FEATURE_ID).unwrap(), 3);
    let store = TaskStore::open(db.clone()).unwrap();
    let task = store
        .create("workspace-example", "create", Origin::Operator, spec())
        .unwrap();
    crate::migrate(&db).unwrap();
    assert_eq!(
        db.schema_version(crate::FEATURE_ID).unwrap(),
        crate::store::MIGRATIONS.len() as i64
    );
    assert_eq!(store.get(&task.workspace_id, &task.id).unwrap(), task);
    let runs = crate::Store::open(db, Default::default()).unwrap();
    assert!(runs.active().unwrap().is_empty());
}

#[test]
fn concurrent_creation_replays_one_task() {
    let f = Fixture::new();
    let mut threads = vec![];
    for _ in 0..4 {
        let store = f.store.clone();
        threads.push(std::thread::spawn(move || {
            store
                .create(
                    "workspace-example",
                    "same-operation",
                    Origin::Operator,
                    spec(),
                )
                .unwrap()
                .id
        }));
    }
    let ids: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(f.store.list("workspace-example", "", 20).unwrap().len(), 1);
}
