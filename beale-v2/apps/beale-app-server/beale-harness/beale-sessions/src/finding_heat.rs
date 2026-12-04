//! Finding-derived session ratings; model usage never contributes to heat.
use beale_storage::HostDatabase;

pub(crate) fn score(
    db: &HostDatabase,
    workspace: &str,
    session: &str,
) -> anyhow::Result<Option<u32>> {
    #[cfg(feature = "findings")]
    {
        beale_findings::session_score(db, workspace, session)
    }
    #[cfg(not(feature = "findings"))]
    {
        let _ = (db, workspace, session);
        Ok(None)
    }
}

#[cfg(feature = "findings")]
pub(crate) fn publish(db: &HostDatabase, workspace: &str, session: &str) -> anyhow::Result<()> {
    use beale_storage::rusqlite::OptionalExtension;
    let job: Option<String> = db.with_connection(|connection| {
        Ok(connection
            .query_row(
                "SELECT id FROM session_recovery WHERE session_key=?1 AND done=0",
                [session],
                |row| row.get(0),
            )
            .optional()?)
    })?;
    if let Some(id) = job {
        let event = beale_contracts::v1::SessionStreamEvent {
            kind: beale_contracts::v1::SessionStreamKind::FindingRatingUpdated as i32,
            finding_score: score(db, workspace, session)?,
            ..Default::default()
        };
        super::recovery::Recovery { db: db.clone(), id }.append(&event, false)?;
    }
    Ok(())
}

#[cfg(all(test, feature = "findings"))]
mod tests {
    use super::*;
    use beale_contracts::v1::{SessionStreamKind, SubmitSessionTurnRequest};
    use beale_storage::WorkspaceRow;
    use prost::Message;
    use serde_json::json;

    #[test]
    fn finding_updates_are_durable_before_the_turn_is_committed() {
        let root = std::env::temp_dir().join(format!(
            "beale-finding-heat-example-{}",
            uuid::Uuid::new_v4()
        ));
        let db = HostDatabase::open(&root).unwrap();
        crate::recovery::migrate(&db).unwrap();
        beale_findings::migrate(&db).unwrap();
        db.replace_workspaces(&[WorkspaceRow {
            id: "workspace-example".into(),
            name: "Example Workspace".into(),
            directory: "example-directory".into(),
            mode: Some(beale_contracts::workspace_mode::WorkspaceMode::Security),
        }])
        .unwrap();
        let request = SubmitSessionTurnRequest::default().encode_to_vec();
        db.with_connection(|db| { db.execute("INSERT INTO session_recovery(id,request,current,session_key) VALUES('job-example',?1,?1,'session-example')", [request])?; Ok(()) }).unwrap();
        let context = beale_findings::ToolContext {
            references: None,
            workspace_id: "workspace-example",
            session_id: "session-example",
            evidence_role: None,
            pending: &[],
        };
        assert_eq!(
            score(&db, context.workspace_id, context.session_id).unwrap(),
            None
        );
        let result: serde_json::Value = serde_json::from_str(&beale_findings::execute(&db, &context, "findings_create", &json!({"title":"Example candidate","summary":"Synthetic observation","hypothesis":"Synthetic boundary","impact_score":95,"reachability_score":85})).unwrap()).unwrap();
        publish(&db, context.workspace_id, context.session_id).unwrap();
        beale_findings::execute(&db, &context, "findings_reject", &json!({"id":result["record"]["id"],"expected_revision":1,"reason":"Synthetic counterexample"})).unwrap();
        publish(&db, context.workspace_id, context.session_id).unwrap();
        drop(db);
        let db = HostDatabase::open(&root).unwrap();
        let recovery = crate::recovery::Recovery {
            db: db.clone(),
            id: "job-example".into(),
        };
        let (events, done) = recovery.events(0).unwrap();
        assert!(!done);
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0].kind,
            SessionStreamKind::FindingRatingUpdated as i32
        );
        assert_eq!(events[0].finding_score, Some(180));
        assert_eq!(events[1].finding_score, None);
        drop(recovery);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }
}
