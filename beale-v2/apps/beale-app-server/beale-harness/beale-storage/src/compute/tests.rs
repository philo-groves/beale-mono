use super::*;
use crate::{AutomationOptions, SessionRow, TurnActivity, TurnMetadata, TurnRow};
use beale_contracts::compute::*;
use uuid::Uuid;
fn root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("beale-compute-example-{}", Uuid::new_v4()))
}
fn cluster() -> Cluster {
    Cluster {
        id: Uuid::new_v4(),
        name: "Example cluster".into(),
        workspace_scope: WorkspaceScope::default(),
        members: vec![Member {
            id: MemberId::Server {
                id: LOCAL_HOST.into(),
            },
            label: "Local app server".into(),
        }],
    }
}
#[test]
fn imports_once_preserving_existing_settings_and_rejects_stale_edits() {
    let root = root();
    std::fs::create_dir_all(&root).unwrap();
    let container = Container {
        id: Uuid::new_v4(),
        name: "Example container".into(),
        engine: ContainerEngine::Podman,
        host: LOCAL_HOST.into(),
        hosts: Vec::new(),
        image: "registry.example.test/os:stable".into(),
        dockerfile: None,
        allow_auto_scaling: true,
        max_concurrent_agents: 3,
    };
    let mut cluster = cluster();
    cluster.members.push(Member {
        id: MemberId::Container { id: container.id },
        label: container.name.clone(),
    });
    let inventory = Inventory {
        clusters: vec![cluster.clone()],
        containers: vec![container.clone()],
    };
    let legacy = root.join("desktop-hive-inventory.json");
    std::fs::write(&legacy, serde_json::to_vec(&inventory).unwrap()).unwrap();
    let db = HostDatabase::open(&root).unwrap();
    let saved = db.compute_inventory().unwrap();
    assert_eq!(saved.inventory, inventory);
    let second = HostDatabase::open(&root).unwrap();
    let updated = db
        .edit_compute_inventory(Mutation {
            expected_revision: saved.revision,
            edit: Edit::RemoveContainer(container.id),
        })
        .unwrap();
    assert_eq!(updated.inventory.clusters[0].members.len(), 1);
    assert!(
        second
            .edit_compute_inventory(Mutation {
                expected_revision: saved.revision,
                edit: Edit::RemoveCluster(cluster.id)
            })
            .unwrap_err()
            .is::<RevisionConflict>()
    );
    assert_eq!(second.compute_inventory().unwrap(), updated);
    std::fs::write(&legacy, b"invalid old file after successful import").unwrap();
    drop(second);
    drop(db);
    let reopened = HostDatabase::open(&root).unwrap();
    assert_eq!(reopened.compute_inventory().unwrap(), updated);
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn invalid_import_never_commits_partial_configuration() {
    let root = root();
    std::fs::create_dir_all(&root).unwrap();
    let legacy = root.join("desktop-hive-inventory.json");
    std::fs::write(&legacy, b"invalid").unwrap();
    assert!(HostDatabase::open(&root).is_err());
    std::fs::write(&legacy, serde_json::to_vec(&Inventory::default()).unwrap()).unwrap();
    let db = HostDatabase::open(&root).unwrap();
    assert!(
        db.compute_inventory()
            .unwrap()
            .inventory
            .clusters
            .is_empty()
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn new_multi_host_container_edits_are_rejected() {
    let root = root();
    let db = HostDatabase::open(&root).unwrap();
    let container = Container {
        id: Uuid::new_v4(),
        name: "Example container".into(),
        engine: ContainerEngine::Docker,
        host: LOCAL_HOST.into(),
        hosts: vec![LOCAL_HOST.into(), "server-example".into()],
        image: "registry.example.test/os:stable".into(),
        dockerfile: None,
        allow_auto_scaling: false,
        max_concurrent_agents: 1,
    };
    let revision = db.compute_inventory().unwrap().revision;
    assert!(
        db.edit_compute_inventory(Mutation {
            expected_revision: revision,
            edit: Edit::SaveContainer(container),
        })
        .is_err()
    );
    assert!(
        db.compute_inventory()
            .unwrap()
            .inventory
            .containers
            .is_empty()
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn session_and_automation_selections_commit_atomically_and_survive_restart() {
    let root = root();
    let db = HostDatabase::open(&root).unwrap();
    let container = Container {
        id: Uuid::new_v4(),
        name: "Example execution container".into(),
        engine: ContainerEngine::Podman,
        host: LOCAL_HOST.into(),
        hosts: Vec::new(),
        image: "registry.example.test/os:stable".into(),
        dockerfile: None,
        allow_auto_scaling: false,
        max_concurrent_agents: 1,
    };
    let mut cluster = cluster();
    cluster.members = vec![Member {
        id: MemberId::Container { id: container.id },
        label: container.name.clone(),
    }];
    let saved = db
        .edit_compute_inventory(Mutation {
            expected_revision: db.compute_inventory().unwrap().revision,
            edit: Edit::SaveContainer(container),
        })
        .unwrap();
    db.edit_compute_inventory(Mutation {
        expected_revision: saved.revision,
        edit: Edit::SaveCluster(cluster.clone()),
    })
    .unwrap();
    let session = SessionRow {
        id: "session-example".into(),
        workspace_id: "workspace-example".into(),
        title: "Example session".into(),
        agent_name: String::new(),
        created_at_ms: 1,
        last_message_at_ms: 2,
    };
    let turn = TurnRow {
        number: 1,
        provider: 1,
        method: 1,
        model: "example-model".into(),
        prompt: "Example task".into(),
        answer: "Example answer".into(),
        duration_ms: 1,
        internal_prompt: false,
    };
    assert!(
        SelectionCommit::admit(
            &db,
            &session.workspace_id,
            Selection {
                validation: Some(Uuid::new_v4()),
                ..Default::default()
            }
        )
        .is_err()
    );
    let append = |commit: &SelectionCommit| {
        db.append_turn_with_metadata(
            &session,
            &turn,
            true,
            TurnActivity {
                tools: &[],
                reasoning: &[],
                commentary: &[],
            },
            Some(("minute", AutomationOptions::default())),
            TurnMetadata {
                extensions: &[commit],
                ..Default::default()
            },
        )
    };
    assert!(db.automation_jobs().unwrap().is_empty());
    let choice = Selection {
        discovery: Some(cluster.id),
        ..Default::default()
    };
    let commit = SelectionCommit::admit(&db, &session.workspace_id, choice.clone()).unwrap();
    let revision = db.compute_inventory().unwrap().revision;
    db.edit_compute_inventory(Mutation {
        expected_revision: revision,
        edit: Edit::RemoveCluster(cluster.id),
    })
    .unwrap();
    append(&commit).unwrap();
    assert_eq!(db.session_compute(&session.id).unwrap(), choice);
    let due = db.automation_jobs().unwrap()[0].next_run_at_ms;
    drop(db);
    let db = HostDatabase::open(&root).unwrap();
    assert_eq!(db.session_compute(&session.id).unwrap(), choice);
    assert_eq!(
        db.claim_due_automation(due).unwrap().unwrap().compute,
        choice
    );
    assert_eq!(
        db.session_compute("old-session-without-selection").unwrap(),
        Selection::default()
    );
    drop(db);
    std::fs::remove_dir_all(root).unwrap();
}
