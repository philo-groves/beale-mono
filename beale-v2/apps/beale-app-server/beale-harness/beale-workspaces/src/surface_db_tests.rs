use super::*;
use beale_contracts::surfaces as wire;
use prost::Message;
use tower::ServiceExt;

fn fixture() -> (PathBuf, WorkspaceStore, String) {
    let base =
        std::env::temp_dir().join(format!("beale-surface-sqlite-example-{}", Uuid::new_v4()));
    fs::create_dir_all(&base).unwrap();
    let store = WorkspaceStore::at(base.join("host")).unwrap();
    let workspace = store
        .create(CreateWorkspaceRequest {
            name: "Example Workspace".into(),
            directory: base.join("workspace").to_string_lossy().into(),
            rules: vec!["Synthetic fixtures only".into()],
            ..Default::default()
        })
        .unwrap();
    (base, store, workspace.id)
}
fn input(name: &str) -> WorkspaceSurfaceInput {
    WorkspaceSurfaceInput {
        definition: Some(SurfaceDefinition {
            type_id: "binary".into(),
            name: name.into(),
            description: "Example searchable parser component".into(),
            locator: Some(SurfaceLocator {
                kind: "freeform".into(),
                value: name.into(),
            }),
            scope: SurfaceScope::InScope as i32,
            scope_state: SurfaceScopeState::Approved as i32,
            ..Default::default()
        }),
        ..Default::default()
    }
}
fn add(store: &WorkspaceStore, id: &str, name: &str) -> wire::Record {
    store
        .mutate_surfaces(
            id,
            wire::Mutate {
                operation_id: Uuid::new_v4().to_string(),
                mutations: vec![wire::Mutation {
                    surface: Some(input(name)),
                    ..Default::default()
                }],
            },
            "operator",
        )
        .unwrap()
        .records
        .remove(0)
}
fn edit(record: &wire::Record, description: &str) -> wire::Mutation {
    let surface = record.surface.as_ref().unwrap();
    let mut definition = surface.definition.clone().unwrap();
    definition.description = description.into();
    wire::Mutation {
        surface: Some(WorkspaceSurfaceInput {
            id: surface.id.clone(),
            definition: Some(definition),
            relationships: surface.relationships.clone(),
        }),
        expected_surface_revision: record.revision,
        ..Default::default()
    }
}

#[test]
fn sqlite_records_preserve_approval_history_and_independent_edits() {
    let (base, store, workspace) = fixture();
    let a = add(&store, &workspace, "Example A");
    let b = add(&store, &workspace, "Example B");
    let request = wire::Mutate {
        operation_id: Uuid::new_v4().to_string(),
        mutations: vec![edit(&a, "Example metadata update")],
    };
    let first = store
        .mutate_surfaces(&workspace, request.clone(), "agent")
        .unwrap();
    assert_eq!(
        first,
        store
            .mutate_surfaces(&workspace, request.clone(), "agent")
            .unwrap()
    );
    let mut changed = request.clone();
    changed.mutations[0]
        .surface
        .as_mut()
        .unwrap()
        .definition
        .as_mut()
        .unwrap()
        .description = "Different input".into();
    assert!(store.mutate_surfaces(&workspace, changed, "agent").is_err());
    assert!(
        store
            .mutate_surfaces(
                &workspace,
                wire::Mutate {
                    operation_id: Uuid::new_v4().to_string(),
                    mutations: vec![edit(&b, "Independent edit")]
                },
                "agent"
            )
            .is_ok()
    );
    let saved = &first.records[0];
    assert_eq!(saved.revision, a.revision + 1);
    assert_eq!(
        saved
            .surface
            .as_ref()
            .unwrap()
            .definition
            .as_ref()
            .unwrap()
            .scope_state,
        SurfaceScopeState::Approved as i32
    );
    assert!(saved.surface.as_ref().unwrap().lineage.is_empty());
    let history = store
        .surface_history(
            &workspace,
            wire::HistoryQuery {
                id: a.surface.as_ref().unwrap().id.clone(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(history.revisions.len(), 2);
    assert_eq!(history.revisions[1].actor, "agent");
    let descriptor: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("workspace/workspace.json")).unwrap()).unwrap();
    assert_eq!(descriptor["schemaVersion"], 11);
    assert_eq!(descriptor["surfaces"].as_array().unwrap().len(), 0);
    drop(store);
    let reopened = WorkspaceStore::at(base.join("host")).unwrap();
    assert_eq!(
        reopened
            .get_surfaces(&workspace, &[a.surface.as_ref().unwrap().id.clone()])
            .unwrap()
            .records[0],
        *saved
    );
    drop(reopened);
    fs::remove_dir_all(base).unwrap();
}
#[test]
fn query_pages_search_changes_and_batch_rollback() {
    let (base, store, workspace) = fixture();
    for i in 0..7 {
        add(&store, &workspace, &format!("Example component {i}"));
    }
    let page = store
        .query_surfaces(
            &workspace,
            wire::Query {
                limit: 3,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(page.records.len(), 3);
    assert!(!page.next_after_id.is_empty());
    assert_eq!(page.total_active, 7);
    let next = store
        .query_surfaces(
            &workspace,
            wire::Query {
                limit: 3,
                after_id: page.next_after_id.clone(),
                map_revision: page.map_revision,
                ..Default::default()
            },
        )
        .unwrap();
    assert_ne!(
        page.records[0].surface.as_ref().unwrap().id,
        next.records[0].surface.as_ref().unwrap().id
    );
    assert_eq!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    text: "parser".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .records
            .len(),
        7
    );
    assert!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    text: "nonexistent".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .records
            .is_empty()
    );
    let mutation = edit(&page.records[0], "Updated example");
    let mut invalid = edit(&page.records[1], "Should roll back");
    invalid.expected_surface_revision += 1;
    assert!(
        store
            .mutate_surfaces(
                &workspace,
                wire::Mutate {
                    operation_id: Uuid::new_v4().to_string(),
                    mutations: vec![mutation.clone(), invalid]
                },
                "operator"
            )
            .is_err()
    );
    assert_eq!(
        store
            .query_surfaces(&workspace, wire::Query::default())
            .unwrap()
            .map_revision,
        page.map_revision
    );
    store
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: Uuid::new_v4().to_string(),
                mutations: vec![mutation],
            },
            "operator",
        )
        .unwrap();
    assert!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    after_id: page.next_after_id,
                    map_revision: page.map_revision,
                    ..Default::default()
                }
            )
            .is_err()
    );
    let changes = store
        .surface_changes(
            &workspace,
            wire::ChangesQuery {
                after_sequence: page.change_cursor,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(changes.records.len(), 1);
    assert!(!changes.more);
    drop(store);
    fs::remove_dir_all(base).unwrap();
}
#[test]
fn migration_preserves_every_legacy_record_edge_and_revision() {
    let (base, store, workspace) = fixture();
    let path = base.join("workspace");
    let mut manifest = WorkspaceStore::read_manifest(&path).unwrap();
    let (mut records, next) = validate_surface_update_with_counter(
        vec![
            input("Example parent"),
            input("Example child"),
            input("Example retired"),
        ],
        &[],
        1,
    )
    .unwrap();
    records[0].relationships.push(StoredRelationship {
        target_id: "S2".into(),
        label: "contains".into(),
        type_id: "contains".into(),
        evidence_refs: Vec::new(),
    });
    records[1].definition.as_mut().unwrap().scope_state = "candidate".into();
    records[1].scope_state = "candidate".into();
    stamp_lineage(&mut records, &[], "operator").unwrap();
    let retired = retire_surface(&records.pop().unwrap(), "operator").unwrap();
    manifest.surfaces = records;
    manifest.retired_surfaces = vec![retired];
    manifest.next_surface_number = next;
    manifest.surfaces_revision = 9;
    let mut model = threat_model::empty("S1");
    model.revision = 2;
    threat_model::write(&path, &model).unwrap();
    write_manifest(&path, &manifest).unwrap();
    let original = fs::read(path.join("workspace.json")).unwrap();
    let expected = serde_json::to_value(&manifest).unwrap();
    store
        .ensure_surfaces(&store.entry(&workspace).unwrap())
        .unwrap();
    store
        .db
        .with_connection(|db| {
            let mut actual = manifest.clone();
            actual.surfaces = surface_db::read_all(db, &workspace, false, true)?;
            actual.retired_surfaces = surface_db::read_all(db, &workspace, true, true)?;
            assert_eq!(serde_json::to_value(actual).unwrap(), expected);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.threat_model(&workspace, "S1").unwrap(),
        threat_model::dto(&model)
    );
    let backup = fs::read_dir(path.join(".beale/surface-migration"))
        .unwrap()
        .map(|r| r.unwrap().path())
        .find(|p| p.file_stem().unwrap().to_string_lossy().len() == 64)
        .unwrap();
    assert_eq!(fs::read(backup).unwrap(), original);
    assert!(
        store
            .get_surfaces(&workspace, &["S3".into()])
            .unwrap()
            .records[0]
            .retired
    );
    assert_eq!(
        add(&store, &workspace, "Example next")
            .surface
            .as_ref()
            .unwrap()
            .id,
        "S4"
    );
    drop(store);
    fs::remove_dir_all(base).unwrap();
}
#[tokio::test]
async fn bounded_routes_require_auth_and_return_shared_contracts() {
    let (base, store, workspace) = fixture();
    add(&store, &workspace, "Example route");
    let app = router("example-token".into(), store.clone());
    for authenticated in [false, true] {
        let mut builder = axum::http::Request::builder()
            .method("POST")
            .uri(wire::QUERY_PATH.replace("{id}", &workspace))
            .header("content-type", beale_contracts::PROTOBUF_CONTENT_TYPE);
        if authenticated {
            builder = builder.header("authorization", "Bearer example-token");
        }
        let response = app
            .clone()
            .oneshot(
                builder
                    .body(axum::body::Body::from(
                        wire::Query::default().encode_to_vec(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            if authenticated {
                StatusCode::OK
            } else {
                StatusCode::UNAUTHORIZED
            }
        );
        if authenticated {
            let bytes = axum::body::to_bytes(response.into_body(), wire::MAX_PAGE_BYTES)
                .await
                .unwrap();
            assert_eq!(wire::Page::decode(bytes).unwrap().records.len(), 1);
        }
    }
    drop(app);
    drop(store);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn export_roundtrip_checksum_rollback_and_publication_recovery() {
    let (base, store, workspace) = fixture();
    let a = add(&store, &workspace, "Example export");
    store
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: "example-edit".into(),
                mutations: vec![edit(&a, "Updated export")],
            },
            "agent",
        )
        .unwrap();
    let mut model = threat_model::empty("S1");
    model.revision = 2;
    store.save_threat(&workspace, &model, 1).unwrap();
    let mut bytes = Vec::new();
    store.export_surfaces(&workspace, &mut bytes).unwrap();
    let target = store
        .create(CreateWorkspaceRequest {
            name: "Example restored".into(),
            directory: base.join("restored").to_string_lossy().into(),
            rules: vec!["Synthetic only".into()],
            ..Default::default()
        })
        .unwrap();
    assert!(
        store
            .import_surfaces(&target.id, &mut bytes.as_slice(), false)
            .is_err()
    );
    let mut corrupt = bytes.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(
        store
            .import_surfaces(&target.id, &mut corrupt.as_slice(), true)
            .is_err()
    );
    assert!(
        !store
            .db
            .with_connection(|db| surface_db::exists(db, &target.id))
            .unwrap()
    );
    store
        .import_surfaces(&target.id, &mut bytes.as_slice(), true)
        .unwrap();
    assert_eq!(
        store
            .get_surfaces(&workspace, &["S1".into()])
            .unwrap()
            .records,
        store
            .get_surfaces(&target.id, &["S1".into()])
            .unwrap()
            .records
    );
    assert_eq!(
        store
            .surface_history(
                &workspace,
                wire::HistoryQuery {
                    id: "S1".into(),
                    ..Default::default()
                }
            )
            .unwrap(),
        store
            .surface_history(
                &target.id,
                wire::HistoryQuery {
                    id: "S1".into(),
                    ..Default::default()
                }
            )
            .unwrap()
    );
    assert_eq!(
        store.threat_model(&workspace, "S1").unwrap(),
        store.threat_model(&target.id, "S1").unwrap()
    );
    assert!(
        store
            .import_surfaces(&target.id, &mut bytes.as_slice(), true)
            .is_err()
    );
    // Simulate publication followed by process loss before descriptor cleanup.
    let mut descriptor = WorkspaceStore::descriptor(&store.entry(&target.id).unwrap()).unwrap();
    descriptor.schema_version = 10;
    write_manifest(&base.join("restored"), &descriptor).unwrap();
    drop(store);
    let reopened = WorkspaceStore::at(base.join("host")).unwrap();
    assert_eq!(
        reopened
            .get_surfaces(&target.id, &["S1".into()])
            .unwrap()
            .records[0]
            .revision,
        2
    );
    assert_eq!(
        WorkspaceStore::descriptor(&reopened.entry(&target.id).unwrap())
            .unwrap()
            .schema_version,
        11
    );
    drop(reopened);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn thirty_independent_writers_preserve_revisions_and_approval() {
    let (base, store, workspace) = fixture();
    let records = (0..30)
        .map(|i| add(&store, &workspace, &format!("Example concurrent {i}")))
        .collect::<Vec<_>>();
    let barrier = Arc::new(std::sync::Barrier::new(30));
    let handles = records
        .into_iter()
        .map(|record| {
            let store = store.clone();
            let workspace = workspace.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                store
                    .mutate_surfaces(
                        &workspace,
                        wire::Mutate {
                            operation_id: Uuid::new_v4().to_string(),
                            mutations: vec![edit(&record, "Concurrent metadata")],
                        },
                        "agent",
                    )
                    .unwrap()
            })
        })
        .collect::<Vec<_>>();
    for handle in handles {
        let result = handle.join().unwrap();
        assert_eq!(result.records[0].revision, 2);
        assert_eq!(
            result.records[0]
                .surface
                .as_ref()
                .unwrap()
                .definition
                .as_ref()
                .unwrap()
                .scope_state,
            SurfaceScopeState::Approved as i32
        );
    }
    drop(store);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn durable_worksets_and_bulk_jobs_resume_without_repeating_commits() {
    let (base, store, workspace) = fixture();
    let records = (0..60)
        .map(|i| add(&store, &workspace, &format!("Example bulk {i}")))
        .collect::<Vec<_>>();
    let command = |action: &str| wire::WorksetCommand {
        workset_id: "example-coverage".into(),
        action: action.into(),
        limit: 100,
        ..Default::default()
    };
    let frozen = store
        .surface_workset(&workspace, command("create"))
        .unwrap();
    assert_eq!(frozen.total, 60);
    add(&store, &workspace, "Example later addition");
    assert_eq!(
        store
            .surface_workset(&workspace, command("create"))
            .unwrap(),
        frozen
    );
    let marked = store
        .surface_workset(
            &workspace,
            wire::WorksetCommand {
                completed_ids: vec!["S1".into()],
                ..command("mark")
            },
        )
        .unwrap();
    assert_eq!(marked.completed, 1);
    let job = |action: &str| wire::JobCommand {
        job_id: "example-bulk".into(),
        action: action.into(),
        ..Default::default()
    };
    store
        .surface_job(
            &workspace,
            wire::JobCommand {
                mutations: records.iter().map(|r| edit(r, "Bulk metadata")).collect(),
                ..job("create")
            },
        )
        .unwrap();
    let progress = store.surface_job(&workspace, job("advance")).unwrap();
    assert_eq!(progress.completed, 50);
    assert_eq!(progress.status, "ready");
    drop(store);
    let store = WorkspaceStore::at(base.join("host")).unwrap();
    let done = store.surface_job(&workspace, job("advance")).unwrap();
    assert_eq!(done.completed, 60);
    assert_eq!(done.status, "completed");
    assert_eq!(store.surface_job(&workspace, job("advance")).unwrap(), done);
    assert_eq!(
        store
            .get_surfaces(&workspace, &["S1".into(), "S60".into()])
            .unwrap()
            .records
            .iter()
            .map(|r| r.revision)
            .collect::<Vec<_>>(),
        vec![2, 2]
    );
    assert_eq!(
        store
            .surface_workset(&workspace, command("page"))
            .unwrap()
            .completed,
        1
    );
    drop(store);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn scope_cache_ignores_metadata_but_invalidates_target_changes() {
    let (base, store, workspace) = fixture();
    let record = add(&store, &workspace, "Example scope");
    assert_eq!(
        store
            .cached_scope_context(&workspace, |d| Ok(d.surfaces[0]
                .definition
                .as_ref()
                .unwrap()
                .locator
                .as_ref()
                .unwrap()
                .value
                .clone()))
            .unwrap(),
        "Example scope"
    );
    let next = store
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: "example-metadata".into(),
                mutations: vec![edit(&record, "Metadata only")],
            },
            "agent",
        )
        .unwrap();
    assert_eq!(
        store
            .cached_scope_context(&workspace, |_| panic!("metadata must not recompile scope"))
            .unwrap(),
        "Example scope"
    );
    let mut mutation = edit(&next.records[0], "Target changes");
    mutation
        .surface
        .as_mut()
        .unwrap()
        .definition
        .as_mut()
        .unwrap()
        .locator
        .as_mut()
        .unwrap()
        .value = "Example new target".into();
    store
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: "example-target".into(),
                mutations: vec![mutation],
            },
            "operator",
        )
        .unwrap();
    assert_eq!(
        store
            .cached_scope_context(&workspace, |d| Ok(d.surfaces[0]
                .definition
                .as_ref()
                .unwrap()
                .locator
                .as_ref()
                .unwrap()
                .value
                .clone()))
            .unwrap(),
        "Example new target"
    );
    drop(store);
    fs::remove_dir_all(base).unwrap();
}

#[test]
#[ignore = "synthetic 1k/10k/100k performance gate"]
fn indexed_surface_load_gate() {
    use std::time::Instant;
    fn percentile(mut samples: Vec<std::time::Duration>) -> std::time::Duration {
        samples.sort();
        samples[(samples.len() * 95 / 100).min(samples.len() - 1)]
    }
    for count in [1_000usize, 10_000, 100_000] {
        let (base, store, workspace) = fixture();
        store
            .ensure_surfaces(&store.entry(&workspace).unwrap())
            .unwrap();
        let began = Instant::now();
        store
            .db
            .with_connection(|db| {
                let tx = db.transaction()?;
                for i in 1..=count {
                    let mut s: StoredSurface =
                        serde_json::from_value(serde_json::json!({"id":format!("S{i}")}))?;
                    s.definition = Some(
                        validate_definition(
                            input(&format!("Example parser {i}")).definition.unwrap(),
                        )
                        .unwrap(),
                    );
                    s = surface_db::hydrate(s);
                    s.created_by = "user".into();
                    stamp_lineage(std::slice::from_mut(&mut s), &[], "operator").unwrap();
                    surface_db::put(&tx, &workspace, &s, i, false, 1)?;
                }
                tx.execute(
                    "UPDATE surface_workspaces SET next_id=?2 WHERE workspace_id=?1",
                    beale_storage::rusqlite::params![workspace, (count + 1) as i64],
                )?;
                tx.commit()?;
                Ok(())
            })
            .unwrap();
        let seed = began.elapsed();
        let mut gets = Vec::new();
        let mut queries = Vec::new();
        for i in 0..100 {
            let started = Instant::now();
            store
                .get_surfaces(&workspace, &[format!("S{}", 1 + (i * 997) % count)])
                .unwrap();
            gets.push(started.elapsed());
            let started = Instant::now();
            store
                .query_surfaces(
                    &workspace,
                    wire::Query {
                        text: "parser".into(),
                        limit: 50,
                        ..Default::default()
                    },
                )
                .unwrap();
            queries.push(started.elapsed());
        }
        let handles = (0..30)
            .map(|i| {
                let store = store.clone();
                let workspace = workspace.clone();
                std::thread::spawn(move || {
                    let mut record = store
                        .get_surfaces(&workspace, &[format!("S{}", i + 1)])
                        .unwrap()
                        .records
                        .remove(0);
                    let mut times = Vec::new();
                    for round in 0..5 {
                        let started = Instant::now();
                        let result = store
                            .mutate_surfaces(
                                &workspace,
                                wire::Mutate {
                                    operation_id: Uuid::new_v4().to_string(),
                                    mutations: vec![edit(
                                        &record,
                                        &format!("Example update {round}"),
                                    )],
                                },
                                "agent",
                            )
                            .unwrap();
                        times.push(started.elapsed());
                        record = result.records[0].clone();
                    }
                    times
                })
            })
            .collect::<Vec<_>>();
        let edits = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        let get = percentile(gets);
        let query = percentile(queries);
        let edit = percentile(edits);
        eprintln!(
            "synthetic records={count} seed={seed:?} get_p95={get:?} query_p95={query:?} edit_30_writers_p95={edit:?}"
        );
        assert!(get.as_millis() < 100);
        assert!(query.as_millis() < 100);
        assert!(edit.as_millis() < 250);
        drop(store);
        fs::remove_dir_all(base).unwrap();
    }
}

#[test]
fn search_is_workspace_scoped_and_draft_relationships_commit_atomically() {
    let (base, store, workspace) = fixture();
    let other = store
        .create(CreateWorkspaceRequest {
            name: "Example other".into(),
            directory: base.join("other").to_string_lossy().into(),
            rules: vec!["Synthetic only".into()],
            ..Default::default()
        })
        .unwrap();
    add(&store, &other.id, "Example privateword");
    assert!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    text: "privateword".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .records
            .is_empty()
    );
    let mut parent = input("Example parent");
    parent.id = "M1".into();
    parent.relationships.push(SurfaceRelationship {
        target_id: "M2".into(),
        type_id: "contains".into(),
        label: "contains".into(),
        ..Default::default()
    });
    let mut child = input("Example child");
    child.id = "M2".into();
    let result = store
        .mutate_surfaces(
            &workspace,
            wire::Mutate {
                operation_id: "example-linked-drafts".into(),
                mutations: vec![
                    wire::Mutation {
                        surface: Some(parent),
                        ..Default::default()
                    },
                    wire::Mutation {
                        surface: Some(child),
                        ..Default::default()
                    },
                ],
            },
            "operator",
        )
        .unwrap();
    assert_eq!(
        result.records[0].surface.as_ref().unwrap().relationships[0].target_id,
        "S2"
    );
    assert_eq!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    parent_id: "S1".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .records
            .len(),
        1
    );
    assert_eq!(
        store
            .query_surfaces(
                &workspace,
                wire::Query {
                    roots_only: true,
                    ..Default::default()
                }
            )
            .unwrap()
            .records
            .len(),
        1
    );
    let original = result.records[0].clone();
    let mut cycle = edit(&result.records[1], "Cycle rejected");
    cycle
        .surface
        .as_mut()
        .unwrap()
        .relationships
        .push(SurfaceRelationship {
            target_id: "S1".into(),
            type_id: "contains".into(),
            label: "contains".into(),
            ..Default::default()
        });
    assert!(
        store
            .mutate_surfaces(
                &workspace,
                wire::Mutate {
                    operation_id: "example-cycle".into(),
                    mutations: vec![cycle]
                },
                "operator"
            )
            .is_err()
    );
    assert_eq!(
        store
            .get_surfaces(&workspace, &["S1".into()])
            .unwrap()
            .records[0],
        original
    );
    drop(store);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn retired_approval_filters_do_not_hide_legacy_surfaces() {
    let (base, store, workspace) = fixture();
    for state in [
        SurfaceScopeState::Unknown,
        SurfaceScopeState::Candidate,
        SurfaceScopeState::Approved,
    ] {
        let mut surface = input(&format!("Example legacy surface {}", state as i32));
        surface.definition.as_mut().unwrap().scope_state = state as i32;
        store
            .mutate_surfaces(
                &workspace,
                wire::Mutate {
                    operation_id: Uuid::new_v4().to_string(),
                    mutations: vec![wire::Mutation {
                        surface: Some(surface),
                        ..Default::default()
                    }],
                },
                "operator",
            )
            .unwrap();
    }
    for state in ["", "unknown", "candidate", "approved"] {
        let page = store
            .query_surfaces(
                &workspace,
                wire::Query {
                    scope_state: state.into(),
                    scope: "in_scope".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(page.records.len(), 3, "retired filter {state}");
    }
    let page = store
        .query_surfaces(
            &workspace,
            wire::Query {
                scope: "out_of_scope".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(page.records.is_empty());
    drop(store);
    fs::remove_dir_all(base).unwrap();
}
