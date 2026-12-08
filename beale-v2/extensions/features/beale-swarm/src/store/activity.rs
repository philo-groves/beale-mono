use super::*;
use beale_contracts::swarm::activity;
pub(super) use beale_contracts::swarm::activity::Kind;

pub(super) const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_activity(
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    actor_id TEXT NOT NULL,
    target_id TEXT,
    detail TEXT NOT NULL,
    at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS swarm_activity_run_sequence ON swarm_activity(run_id,sequence);
";

pub(super) fn record(
    db: &Connection,
    run_id: &str,
    kind: Kind,
    actor_id: &str,
    target_id: Option<&str>,
    detail: &str,
) -> Result<()> {
    let kind = serde_json::to_string(&kind)?;
    let detail = detail.chars().take(120).collect::<String>();
    db.execute(
        "INSERT INTO swarm_activity(run_id,kind,actor_id,target_id,detail,at_ms)
         VALUES(?1,?2,?3,?4,?5,unixepoch('now')*1000)",
        params![run_id, kind, actor_id, target_id, detail],
    )?;
    Ok(())
}

impl Store {
    pub fn activity_session_page(&self, request: &activity::Request) -> Result<activity::Response> {
        request.validate().map_err(anyhow::Error::msg)?;
        let ascending = request.after_sequence.is_some();
        let (comparison, direction) = if ascending {
            (">", "ASC")
        } else {
            (">=", "DESC")
        };
        let cursor = i64::try_from(request.after_sequence.unwrap_or(0))?;
        let sql = format!(
            "SELECT a.sequence,a.run_id,a.kind,a.actor_id,a.target_id,a.detail,a.at_ms
             FROM swarm_activity a JOIN swarm_runs r ON r.id=a.run_id
             WHERE r.workspace_id=?1 AND r.session_id=?2 AND a.sequence {comparison} ?3
             ORDER BY a.sequence {direction} LIMIT ?4"
        );
        self.db.with_connection(|db| {
            let mut statement = db.prepare(&sql)?;
            let rows = statement
                .query_map(
                    params![
                        request.workspace_id,
                        request.session_id,
                        cursor,
                        i64::try_from(request.limit + 1)?
                    ],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, String>(5)?,
                            row.get::<_, i64>(6)?,
                        ))
                    },
                )?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let has_more = rows.len() > request.limit;
            let mut entries = rows
                .into_iter()
                .take(request.limit)
                .map(
                    |(sequence, run_id, kind, actor_id, target_id, detail, at_ms)| {
                        Ok(activity::Entry {
                            sequence: u64::try_from(sequence)?,
                            run_id,
                            kind: serde_json::from_str(&kind)?,
                            actor_id,
                            target_id,
                            detail,
                            at_ms: u64::try_from(at_ms)?,
                        })
                    },
                )
                .collect::<Result<Vec<_>>>()?;
            if !ascending {
                entries.reverse();
            }
            Ok(activity::Response {
                version: activity::VERSION,
                workspace_id: request.workspace_id.clone(),
                session_id: request.session_id.clone(),
                entries,
                has_more,
            })
        })
    }
}
