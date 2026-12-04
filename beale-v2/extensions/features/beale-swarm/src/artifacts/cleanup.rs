//! Reclamation uses terminal ownership, never elapsed time or lease expiry.
//! Keep intent/result receipts permanently so a lost acknowledgement can replay.
use super::*;
use beale_storage::rusqlite::Connection;
use std::fs::{File, OpenOptions, TryLockError};

pub const MIGRATION: &str = "
CREATE TABLE IF NOT EXISTS swarm_artifact_cleanup(
 transfer_id TEXT PRIMARY KEY REFERENCES swarm_artifact_transfers(id),
 reclaimed INTEGER NOT NULL DEFAULT 0 CHECK(reclaimed IN (0,1)));
CREATE INDEX IF NOT EXISTS swarm_artifact_catalog_transfer ON swarm_artifact_catalog(transfer_id);
CREATE INDEX IF NOT EXISTS swarm_artifact_sources ON swarm_artifact_transfers(json_extract(document,'$.source_transfer'));
";
pub const BATCH_SIZE: u32 = 128;

#[derive(Debug, Default)]
pub struct CleanupBatch {
    pub next: Option<String>,
    pub reclaimed: u32,
    pub failures: u32,
}

impl Store {
    /// Locks live outside the reclaimed directory and must never be unlinked:
    /// replacing a lock inode would allow two processes to own the same transfer.
    pub(super) fn transfer_lock(&self, id: &str, wait: bool) -> Result<Option<File>> {
        ensure!(
            uuid::Uuid::parse_str(id)?.to_string() == id,
            "invalid transfer identity"
        );
        ensure!(
            io::regular(&self.root)?.is_dir(),
            "artifact root unavailable"
        );
        let locks = self.root.join(".locks");
        match std::fs::create_dir(&locks) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        ensure!(
            io::regular(&locks)?.is_dir(),
            "artifact lock directory unavailable"
        );
        let path = locks.join(id);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => ensure!(io::regular(&path)?.is_file(), "invalid artifact lock"),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        if wait {
            file.lock()?;
        } else {
            match file.try_lock() {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        Ok(Some(file))
    }

    /// The host checks canonical assignment/operation state on this transaction's
    /// connection. It must not infer abandonment from missing or stale leases.
    pub fn cleanup(
        &self,
        after: Option<&str>,
        abandoned: impl Fn(&Connection, &str, &str) -> Result<bool>,
    ) -> Result<CleanupBatch> {
        let ids = self.db.with_connection(|db| {
            let mut query = db.prepare(
                "SELECT t.id FROM swarm_artifact_transfers t
                LEFT JOIN swarm_artifact_cleanup g ON g.transfer_id=t.id
                WHERE coalesce(g.reclaimed,0)=0 AND t.id>?1
                  AND NOT EXISTS(SELECT 1 FROM swarm_artifact_catalog c WHERE c.transfer_id=t.id)
                ORDER BY t.id LIMIT ?2",
            )?;
            Ok(query
                .query_map(params![after.unwrap_or(""), BATCH_SIZE], |r| {
                    r.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })?;
        let mut batch = CleanupBatch {
            next: if ids.len() == BATCH_SIZE as usize {
                ids.last().cloned()
            } else {
                None
            },
            ..Default::default()
        };
        for id in ids {
            // One bad directory or busy upload cannot starve the rest of a page.
            match self.reclaim(&id, &abandoned) {
                Ok(true) => batch.reclaimed += 1,
                Ok(false) => {}
                Err(_) => batch.failures += 1,
            }
        }
        Ok(batch)
    }

    fn reclaim(
        &self,
        id: &str,
        abandoned: &impl Fn(&Connection, &str, &str) -> Result<bool>,
    ) -> Result<bool> {
        let Some(_lock) = self.transfer_lock(id, false)? else {
            return Ok(false);
        };
        if !self.mark_abandoned(id, abandoned)? {
            return Ok(false);
        }
        self.remove_spool(id)?;
        self.db.with_connection(|db| {
            let tx = db.transaction()?;
            tx.execute(
                "DELETE FROM swarm_artifact_entries WHERE transfer_id=?1",
                [id],
            )?;
            tx.execute(
                "DELETE FROM swarm_artifact_usage WHERE transfer_id=?1",
                [id],
            )?;
            tx.execute(
                "UPDATE swarm_artifact_cleanup SET reclaimed=1 WHERE transfer_id=?1",
                [id],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        Ok(true)
    }

    fn mark_abandoned(
        &self,
        id: &str,
        abandoned: &impl Fn(&Connection, &str, &str) -> Result<bool>,
    ) -> Result<bool> {
        self.db.with_connection(|db| {
            let tx=db.transaction()?;
            let protected:bool=tx.query_row("SELECT
                EXISTS(SELECT 1 FROM swarm_artifact_catalog WHERE transfer_id=?1) OR
                EXISTS(SELECT 1 FROM swarm_artifact_transfers WHERE json_extract(document,'$.source_transfer')=?1)",[id],|r|r.get(0))?;
            if protected {return Ok(false);}
            let (assignment,operation,result):(String,String,Option<String>)=tx.query_row(
                "SELECT assignment_id,operation_id,result FROM swarm_artifact_transfers WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
            if result.is_none() && !abandoned(&tx,&assignment,&operation)? {return Ok(false);}
            let terminal=json!({"failed":true,"message":"Artifact transfer was abandoned after its owning operation or agent finished. No artifact was published."});
            tx.execute("UPDATE swarm_artifact_transfers SET result=coalesce(result,?2) WHERE id=?1",params![id,serde_json::to_string(&terminal)?])?;
            tx.execute("INSERT OR IGNORE INTO swarm_artifact_cleanup(transfer_id) VALUES(?1)",[id])?;
            tx.commit()?;Ok(true)
        })
    }

    fn remove_spool(&self, id: &str) -> Result<()> {
        ensure!(
            uuid::Uuid::parse_str(id)?.to_string() == id,
            "invalid transfer identity"
        );
        ensure!(
            io::regular(&self.root)?.is_dir(),
            "artifact root unavailable"
        );
        let root = self.root.canonicalize()?;
        let path = root.join(id);
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        ensure!(io::regular(&path)?.is_dir(), "invalid transfer directory");
        let resolved = path.canonicalize()?;
        ensure!(
            resolved.parent() == Some(root.as_path()),
            "transfer directory escaped artifact storage"
        );
        // Reject reparse points/links before deleting. Unknown filesystem data is
        // retained for operator inspection; no user workspace paths are used.
        let mut pending = vec![resolved.clone()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory)? {
                let entry = entry?;
                let metadata = io::regular(&entry.path())?;
                if metadata.is_dir() {
                    pending.push(entry.path());
                }
            }
        }
        std::fs::remove_dir_all(&resolved)?;
        io::sync_parent(&resolved)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
