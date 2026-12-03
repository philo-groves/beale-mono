//! Host-owned evidence provenance. Callers record only authenticated, successful
//! tool receipts, in the same transaction as their canonical result.
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    pub id: String,
    pub workspace_id: String,
    pub session_id: String,
    pub assignment_id: String,
    pub name: String,
    pub output_sha256: String,
    pub agent_role: String,
    pub started_at_ms: i64,
}

pub fn digest(output: &str) -> String {
    format!("{:x}", Sha256::digest(output.as_bytes()))
}

pub fn lookup(db: &Connection, workspace: &str, id: &str) -> Result<Option<Source>> {
    Ok(db.query_row(
        "SELECT id,workspace_id,session_id,assignment_id,name,output_sha256,agent_role,started_at_ms FROM tool_evidence WHERE workspace_id=?1 AND id=?2",
        params![workspace,id],
        |r| Ok(Source { id:r.get(0)?, workspace_id:r.get(1)?, session_id:r.get(2)?, assignment_id:r.get(3)?, name:r.get(4)?, output_sha256:r.get(5)?, agent_role:r.get(6)?, started_at_ms:r.get(7)? })
    ).optional()?)
}

pub fn record(db: &Connection, source: &Source) -> Result<()> {
    ensure!(
        source.started_at_ms > 0 && source.output_sha256.len() == 64,
        "invalid evidence provenance"
    );
    db.execute(
        "INSERT OR IGNORE INTO tool_evidence VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            source.id,
            source.workspace_id,
            source.session_id,
            source.assignment_id,
            source.name,
            source.output_sha256,
            source.agent_role,
            source.started_at_ms
        ],
    )?;
    ensure!(
        lookup(db, &source.workspace_id, &source.id)?.as_ref() == Some(source),
        "evidence source conflict"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn evidence_replay_preserves_original_provenance_and_transaction_rollback() {
        let root =
            std::env::temp_dir().join(format!("beale-evidence-example-{}", uuid::Uuid::new_v4()));
        let db = crate::HostDatabase::open(&root).unwrap();
        db.with_connection(|connection| {
            let mut source = Source {
                id: "tool-example".into(),
                workspace_id: "workspace-example".into(),
                session_id: "session-example".into(),
                assignment_id: "assignment-example".into(),
                name: "read".into(),
                output_sha256: digest("Synthetic output"),
                agent_role: "worker".into(),
                started_at_ms: 100,
            };
            {
                let tx = connection.transaction()?;
                record(&tx, &source)?;
                // A receipt that does not commit must not publish evidence.
            }
            assert!(lookup(connection, &source.workspace_id, &source.id)?.is_none());
            record(connection, &source)?;
            record(connection, &source)?;
            source.started_at_ms = 200;
            assert!(record(connection, &source).is_err());
            source.started_at_ms = 100;
            source.agent_role = "other-role".into();
            assert!(record(connection, &source).is_err());
            source.workspace_id = "workspace-other".into();
            assert!(record(connection, &source).is_err());
            assert!(lookup(connection, &source.workspace_id, &source.id)?.is_none());
            assert_eq!(
                lookup(connection, "workspace-example", &source.id)?
                    .unwrap()
                    .started_at_ms,
                100
            );
            Ok(())
        })
        .unwrap();
        drop(db);
        let reopened = crate::HostDatabase::open(&root).unwrap();
        reopened
            .with_connection(|db| {
                assert!(lookup(db, "workspace-example", "tool-example")?.is_some());
                Ok(())
            })
            .unwrap();
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}
