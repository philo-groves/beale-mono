use super::*;
use crate::flow::{Flow, Lineage};
use std::sync::Arc;
mod task_queue;

#[test]
fn migration_restores_cancelled_child_status_from_saved_run() {
    let path = std::env::temp_dir().join(format!("beale-swarm-example-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &MIGRATIONS[..MIGRATIONS.len() - 1])
        .unwrap();
    db.with_connection(|connection| {
        connection.execute_batch(
            "INSERT INTO workspaces(id,name,directory,ordinal) VALUES('workspace-example','Example','example-directory',0);
             INSERT INTO sessions(id,workspace_id,title,created_at_ms) VALUES('session-example','workspace-example','Example',1);
             INSERT INTO session_turns(session_id,number,provider,method,model,prompt,answer) VALUES('session-example',1,1,1,'model-example','Example','Example');
             INSERT INTO session_child_turns(session_id,parent_turn,agent_id,role,task,result,is_error,messages_json,reasoning_json,completed_at_ms)
             VALUES('session-example',1,'child-example','worker','Example task','',1,'[]','[]',2);
             INSERT INTO swarm_runs(id,workspace_id,session_id,document,initial,host_config)
             VALUES('run-example','workspace-example','session-example',
               '{\"agents\":[{\"id\":\"child-example\",\"status\":\"cancelled\"}]}','{}','{}');",
        )?;
        Ok(())
    })
    .unwrap();
    migrate(&db).unwrap();
    migrate(&db).unwrap();
    let child = db.session_children("session-example").unwrap();
    assert_eq!(child.len(), 1);
    assert_eq!(child[0].status, "cancelled");
    assert!(!child[0].is_error);
}

struct Fixture {
    path: std::path::PathBuf,
    store: Store,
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
        let path = std::env::temp_dir().join(format!("beale-swarm-example-{}", Uuid::new_v4()));
        let store = Store::open(HostDatabase::open(&path).unwrap(), Registry::default()).unwrap();
        let run = Run {
            schema_version: SCHEMA_VERSION,
            id: "run-example".into(),
            workspace_id: "workspace-example".into(),
            session_id: "session-example".into(),
            flow: FlowId::lineage(),
            revision: 0,
            root_agent_id: "root-example".into(),
            agents: vec![Agent {
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: true,
                id: "root-example".into(),
                assignment_id: "assignment-example".into(),
                parent_id: None,
                role: "lead".into(),
                task: "Example root task".into(),
                status: AgentStatus::Queued,
                cancel_requested: false,
                outcome: None,
            }],
        };
        store
            .start(
                run,
                &serde_json::json!({"private_profile":"example-profile"}),
            )
            .unwrap();
        Self {
            _cleanup: Cleanup(path.clone()),
            path,
            store,
        }
    }
    fn running(&self, id: &str) {
        self.store.plan("run-example").unwrap();
        self.store.observe("run-example", id, None, false).unwrap();
    }
    fn child(&self, parent: &str, op: &str) -> Agent {
        self.store
            .delegate(
                "run-example",
                parent,
                op,
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Independent example task".into(),
                },
            )
            .unwrap()
    }
    fn finish(&self, id: &str) {
        self.store
            .observe(
                "run-example",
                id,
                Some(Outcome {
                    ending: Ending::Answer,
                    answer: "Synthetic result".into(),
                }),
                false,
            )
            .unwrap();
    }
}

#[test]
fn metric_samples_follow_committed_lineage_revisions_and_page_by_cursor() {
    let f = Fixture::new();
    let initial = metrics::session_metrics(&f.store.db, "session-example", None, 0, 1)
        .unwrap()
        .unwrap();
    assert_eq!(initial.run_count, 1);
    assert_eq!(initial.current.queued, 1);
    assert_eq!(initial.samples[0].revision, 0);
    assert!(initial.history_complete);
    assert!(!initial.has_more);

    f.running("root-example");
    let first = metrics::session_metrics(&f.store.db, "session-example", Some("run-example"), 0, 1)
        .unwrap()
        .unwrap();
    assert!(first.has_more);
    assert_eq!(first.samples[0].revision, 0);
    let second = metrics::session_metrics(
        &f.store.db,
        "session-example",
        Some("run-example"),
        first.next_id,
        1,
    )
    .unwrap()
    .unwrap();
    assert_eq!(second.samples[0].revision, 1);
    assert_eq!(second.current.running, 1);
    assert_eq!(second.sampled_peak_running, 1);
    assert!(
        metrics::session_metrics(&f.store.db, "session-example", Some("run-other"), 0, 1)
            .unwrap()
            .is_none()
    );

    f.store
        .db
        .with_connection(|db| {
            db.execute(
                "DELETE FROM swarm_metric_samples WHERE run_id='run-example' AND revision=0",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let legacy = metrics::session_metrics(&f.store.db, "session-example", None, 0, 1)
        .unwrap()
        .unwrap();
    assert_eq!(legacy.current.running, 1);
    assert!(!legacy.history_complete);
}

#[test]
fn guest_review_uses_only_operator_task_instructions() {
    use beale_contracts::swarm::tasks::{Origin, Priority, TaskSpec};
    let f = Fixture::new();
    let tasks = crate::tasks::TaskStore::open(f.store.db.clone()).unwrap();
    let task = tasks
        .create(
            "workspace-example",
            "operator-task-example",
            Origin::Operator,
            TaskSpec {
                description: "Example tool setup".into(),
                instructions: "The operator allows installing example CLI tools.".into(),
                invalidation_condition: "The example fixture is unavailable.".into(),
                completion_criteria: "Record the synthetic result.".into(),
                priority: Priority::Normal,
                purpose: beale_contracts::runner::Purpose::Discovery,
                depends_on: vec![],
            },
        )
        .unwrap();
    f.store.db.with_connection(|db| {
        db.execute(
            "INSERT INTO swarm_manual_tasks(task_id,run_id,session_id,agent_id,attempt_id,queued_at_ms) VALUES(?1,'run-operator-example','session-operator-example','agent-operator-example','attempt-operator-example',1)",
            [&task.id],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(
        f.store
            .operator_session_prompt("session-operator-example")
            .unwrap()
            .as_deref(),
        Some("Example tool setup\n\nThe operator allows installing example CLI tools.")
    );
    assert!(
        f.store
            .operator_session_prompt("session-agent-example")
            .unwrap()
            .is_none()
    );
}

#[test]
fn nested_lineage_scopes_results_and_joins_descendants() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    let grandchild = f.child(&child.id, "nested-example");
    f.running(&grandchild.id);
    assert!(
        f.store
            .view("run-example", &child.id, "root-example")
            .is_err()
    );
    assert_eq!(
        f.store
            .view("run-example", &child.id, &child.id)
            .unwrap()
            .len(),
        2
    );
    f.finish("root-example");
    f.finish(&child.id);
    f.store.plan("run-example").unwrap();
    assert!(!f.store.get("run-example").unwrap().finished());
    f.finish(&grandchild.id);
    for _ in 0..3 {
        f.store.plan("run-example").unwrap();
    }
    assert!(
        f.store
            .get("run-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.status == AgentStatus::Completed)
    );
}
#[test]
fn review_child_cannot_start_subreviews_without_an_explicit_grant() {
    let f = Fixture::new();
    f.running("root-example");
    let request: Delegate = serde_json::from_value(serde_json::json!({
        "role": "Example reviewer",
        "task": "Review synthetic evidence and report directly",
        "purpose": "discovery"
    }))
    .unwrap();
    assert!(!request.allow_subdelegation);
    let reviewer = f
        .store
        .delegate("run-example", "root-example", "review-example", &request)
        .unwrap();
    f.running(&reviewer.id);
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    assert!(
        !reopened
            .get("run-example")
            .unwrap()
            .agent(&reviewer.id)
            .unwrap()
            .allow_subdelegation
    );
    let error = reopened
        .delegate("run-example", &reviewer.id, "subreview-example", &request)
        .unwrap_err();
    assert!(error.to_string().contains("cannot delegate further"));
    assert_eq!(reopened.get("run-example").unwrap().agents.len(), 2);
    let coordinator = f
        .store
        .delegate(
            "run-example",
            "root-example",
            "coordinator-example",
            &Delegate {
                role: "coordinator".into(),
                task: "Coordinate independent synthetic checks".into(),
                allow_subdelegation: true,
                ..request
            },
        )
        .unwrap();
    f.running(&coordinator.id);
    f.store
        .delegate(
            "run-example",
            &coordinator.id,
            "worker-example",
            &Delegate {
                role: "worker".into(),
                task: "Inspect one synthetic file".into(),
                purpose: beale_contracts::runner::Purpose::Discovery,
                allow_subdelegation: false,
            },
        )
        .unwrap();
}
#[test]
fn lost_delegation_ack_and_restart_keep_one_child_and_reject_conflicts() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    let reopened = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
    let request = Delegate {
        purpose: beale_contracts::runner::Purpose::Discovery,
        allow_subdelegation: true,
        role: "worker".into(),
        task: "Independent example task".into(),
    };
    assert_eq!(
        reopened
            .delegate("run-example", "root-example", "delegate-example", &request)
            .unwrap(),
        child
    );
    assert!(
        reopened
            .delegate(
                "run-example",
                "root-example",
                "delegate-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    task: "Different task".into(),
                    ..request
                }
            )
            .is_err()
    );
    let plan = reopened.plan("run-example").unwrap();
    assert_eq!(plan, vec![Directive::Dispatch(child.id.clone())]);
    assert_eq!(reopened.plan("run-example").unwrap(), plan);
    assert_eq!(reopened.get("run-example").unwrap().agents.len(), 2);
}
#[test]
fn cancellation_preserves_unknown_execution_and_prevents_new_children() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    f.store
        .observe("run-example", &child.id, None, true)
        .unwrap();
    f.store
        .cancel("run-example", "root-example", "root-example")
        .unwrap();
    assert!(
        f.store
            .delegate(
                "run-example",
                &child.id,
                "late-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Late task".into()
                }
            )
            .is_err()
    );
    f.store.plan("run-example").unwrap();
    assert_eq!(
        f.store
            .get("run-example")
            .unwrap()
            .agent(&child.id)
            .unwrap()
            .status,
        AgentStatus::Uncertain
    );
    assert!(f.store.not_dispatched("run-example", &child.id).is_err());
    f.finish("root-example");
    f.store.plan("run-example").unwrap();
    assert!(!f.store.get("run-example").unwrap().finished());
    f.store
        .observe(
            "run-example",
            &child.id,
            Some(Outcome {
                ending: Ending::Stopped,
                answer: "Confirmed termination".into(),
            }),
            false,
        )
        .unwrap();
    for _ in 0..2 {
        f.store.plan("run-example").unwrap();
    }
    assert!(
        f.store
            .get("run-example")
            .unwrap()
            .agents
            .iter()
            .all(|a| a.status == AgentStatus::Cancelled)
    );
}
struct Deferred;
impl Flow for Deferred {
    fn id(&self) -> FlowId {
        FlowId {
            name: "example-deferred".into(),
            version: 1,
        }
    }
    fn admit(&self, run: &Run, parent: &Agent, request: &Delegate) -> Result<()> {
        Lineage.admit(run, parent, request)
    }
    fn plan(&self, _: &Run) -> Result<Vec<Directive>> {
        Ok(vec![])
    }
}
#[test]
fn flow_versions_are_pinned_and_alternate_policy_needs_no_store_changes() {
    let f = Fixture::new();
    let mut registry = Registry::default();
    registry.register(Arc::new(Deferred)).unwrap();
    assert!(registry.register(Arc::new(Deferred)).is_err());
    let store = Store::open(HostDatabase::open(&f.path).unwrap(), registry).unwrap();
    let mut run = f.store.get("run-example").unwrap();
    run.id = "deferred-example".into();
    run.flow = Deferred.id();
    run.agents[0].assignment_id = "deferred-assignment".into();
    store.start(run, &serde_json::json!({})).unwrap();
    assert!(store.plan("deferred-example").unwrap().is_empty());
    assert!(f.store.plan("deferred-example").is_err());
    assert_eq!(
        store.get("deferred-example").unwrap().agents[0].status,
        AgentStatus::Queued
    );
}
#[test]
fn concurrent_duplicate_delegation_is_atomic() {
    let f = Fixture::new();
    f.running("root-example");
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let store = f.store.clone();
            std::thread::spawn(move || {
                store
                    .delegate(
                        "run-example",
                        "root-example",
                        "same-operation",
                        &Delegate {
                            purpose: beale_contracts::runner::Purpose::Discovery,
                            allow_subdelegation: true,
                            role: "worker".into(),
                            task: "Example task".into(),
                        },
                    )
                    .unwrap()
                    .id
            })
        })
        .collect();
    let ids: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(f.store.get("run-example").unwrap().agents.len(), 2);
}
#[test]
fn failed_children_propagate_without_rewriting_parent_answer() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.running(&child.id);
    f.finish("root-example");
    f.store
        .observe(
            "run-example",
            &child.id,
            Some(Outcome {
                ending: Ending::Interrupted,
                answer: "Example failure".into(),
            }),
            false,
        )
        .unwrap();
    for _ in 0..2 {
        f.store.plan("run-example").unwrap();
    }
    let run = f.store.get("run-example").unwrap();
    assert_eq!(run.agents[0].status, AgentStatus::Failed);
    assert_eq!(
        run.agents[0].outcome.as_ref().unwrap().answer,
        "Synthetic result"
    );
}

// Product schema from the removed Swarms implementation, with synthetic rows.
const REMOVED_SWARMS: &str = "
CREATE TABLE swarm_scans(id TEXT PRIMARY KEY, document TEXT NOT NULL);
CREATE TABLE swarm_receipts(scan_id TEXT NOT NULL REFERENCES swarm_scans(id), actor TEXT NOT NULL,
 operation_id TEXT NOT NULL, content TEXT NOT NULL, result TEXT NOT NULL,
 PRIMARY KEY(scan_id, actor, operation_id));
INSERT INTO swarm_scans VALUES('scan-example','{}');
INSERT INTO swarm_receipts VALUES('scan-example','actor-example','operation-example','Example input','Example result');
";

#[test]
fn removed_swarms_receipts_do_not_collide_with_new_lineage_or_change() {
    let path =
        std::env::temp_dir().join(format!("beale-swarm-migration-example-{}", Uuid::new_v4()));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema("swarms", &[REMOVED_SWARMS]).unwrap();
    for _ in 0..2 {
        Store::open(db.clone(), Registry::default()).unwrap();
    }
    assert_eq!(
        db.schema_version(crate::FEATURE_ID).unwrap(),
        MIGRATIONS.len() as i64
    );
    assert_eq!(db.schema_version("swarms").unwrap(), 1);
    db.with_connection(|connection| {
        let row: (String, String) = connection.query_row(
            "SELECT content,result FROM swarm_receipts WHERE scan_id='scan-example'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(row, ("Example input".into(), "Example result".into()));
        let count: i64 =
            connection.query_row("SELECT count(*) FROM swarm_lineage_receipts", [], |r| {
                r.get(0)
            })?;
        assert_eq!(count, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn schema_one_upgrade_preserves_lineage_and_delegation_replay() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    let before = f.store.get("run-example").unwrap();
    f.store.db.with_connection(|connection| {
        connection.execute_batch("ALTER TABLE swarm_lineage_receipts RENAME TO swarm_receipts; UPDATE schema_versions SET version=1 WHERE owner='beale-swarm';")?;Ok(())
    }).unwrap();
    for _ in 0..2 {
        let store = Store::open(HostDatabase::open(&f.path).unwrap(), Registry::default()).unwrap();
        assert_eq!(store.get("run-example").unwrap(), before);
        let replay = store
            .delegate(
                "run-example",
                "root-example",
                "delegate-example",
                &Delegate {
                    purpose: beale_contracts::runner::Purpose::Discovery,
                    allow_subdelegation: true,
                    role: "worker".into(),
                    task: "Independent example task".into(),
                },
            )
            .unwrap();
        assert_eq!(replay, child);
        assert_eq!(
            store.db.schema_version(crate::FEATURE_ID).unwrap(),
            MIGRATIONS.len() as i64
        );
    }
}

#[test]
fn legacy_purpose_migration_preserves_inherited_validation_and_receipt_replay() {
    let f = Fixture::new();
    f.running("root-example");
    let child = f.child("root-example", "delegate-example");
    f.store.db.with_connection(|db| {
        db.execute_batch("UPDATE swarm_runs SET host_config=json_set(host_config,'$.root',json('{\"purpose\":\"validation\"}')),
          document=json_set(document,'$.schema_version',1,'$.agents',json((SELECT json_group_array(json_remove(value,'$.purpose')) FROM json_each(document,'$.agents')))),
          initial=json_set(initial,'$.schema_version',1,'$.agents',json((SELECT json_group_array(json_remove(value,'$.purpose')) FROM json_each(initial,'$.agents'))));
          UPDATE swarm_lineage_receipts SET request=json_remove(request,'$.purpose');
          UPDATE schema_versions SET version=2 WHERE owner='beale-swarm';")?;Ok(())
    }).unwrap();
    let upgraded = Store::open(f.store.db.clone(), Registry::default()).unwrap();
    let run = upgraded.get("run-example").unwrap();
    assert_eq!(run.schema_version, 2);
    assert!(
        run.agents
            .iter()
            .all(|a| a.purpose == beale_contracts::runner::Purpose::Validation)
    );
    let replay = upgraded
        .delegate(
            "run-example",
            "root-example",
            "delegate-example",
            &Delegate {
                role: "worker".into(),
                task: "Independent example task".into(),
                purpose: beale_contracts::runner::Purpose::Validation,
                allow_subdelegation: true,
            },
        )
        .unwrap();
    assert_eq!(replay.id, child.id);
}

#[test]
fn incompatible_claimed_schema_one_is_left_unchanged() {
    let path = std::env::temp_dir().join(format!(
        "beale-swarm-invalid-schema-example-{}",
        Uuid::new_v4()
    ));
    let _cleanup = Cleanup(path.clone());
    let db = HostDatabase::open(&path).unwrap();
    db.migrate_schema(crate::FEATURE_ID, &[REMOVED_SWARMS])
        .unwrap();
    assert!(Store::open(db.clone(), Registry::default()).is_err());
    assert_eq!(db.schema_version(crate::FEATURE_ID).unwrap(), 1);
    db.with_connection(|connection| {
        let old: i64 =
            connection.query_row("SELECT count(*) FROM swarm_receipts", [], |r| r.get(0))?;
        let new: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='swarm_lineage_receipts')",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(old, 1);
        assert!(!new);
        Ok(())
    })
    .unwrap();
}
