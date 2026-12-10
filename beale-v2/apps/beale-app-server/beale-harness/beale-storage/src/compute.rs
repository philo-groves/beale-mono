//! Canonical compute inventory and immutable session selections.
use crate::{CommittedTurn, HostDatabase, TurnExtension};
use anyhow::{Context, Result, ensure};
use beale_contracts::compute::{
    Edit, Inventory, MAX_INVENTORY_BYTES, Mutation, Selection, Snapshot,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE compute_inventory(singleton INTEGER PRIMARY KEY CHECK(singleton=1), revision INTEGER NOT NULL, document TEXT NOT NULL, imported INTEGER NOT NULL);
INSERT INTO compute_inventory VALUES(1,0,'{"clusters":[],"containers":[]}',0);
CREATE TABLE session_compute(session_id TEXT PRIMARY KEY REFERENCES sessions(id), document TEXT NOT NULL);
"#,
    r#"
CREATE TABLE compute_peer_containers(container_id TEXT PRIMARY KEY, peer_id TEXT NOT NULL);
"#,
];
#[derive(Debug)]
pub struct RevisionConflict;
impl std::fmt::Display for RevisionConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Inventory changed; reload before saving.")
    }
}
impl std::error::Error for RevisionConflict {}

pub(crate) fn initialize(db: &mut Connection, root: &Path) -> Result<()> {
    crate::schema::apply(db, "compute", MIGRATIONS)?;
    let tx = db.transaction()?;
    let imported: bool = tx.query_row(
        "SELECT imported FROM compute_inventory WHERE singleton=1",
        [],
        |r| r.get(0),
    )?;
    if !imported {
        let path = root.join("desktop-hive-inventory.json");
        let inventory = match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                ensure!(
                    meta.is_file()
                        && !meta.is_symlink()
                        && meta.len() <= MAX_INVENTORY_BYTES as u64,
                    "invalid legacy inventory file"
                );
                serde_json::from_slice::<Inventory>(&std::fs::read(&path)?)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Inventory::default(),
            Err(e) => return Err(e.into()),
        };
        inventory.validate()?;
        tx.execute(
            "UPDATE compute_inventory SET revision=1,document=?1,imported=1 WHERE singleton=1",
            [serde_json::to_string(&inventory)?],
        )?;
    }
    tx.commit()?;
    Ok(())
}
fn snapshot(db: &Connection) -> Result<Snapshot> {
    let (revision, document): (i64, String) = db.query_row(
        "SELECT revision,document FROM compute_inventory WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Snapshot {
        revision: u64::try_from(revision)?,
        inventory: serde_json::from_str(&document)?,
    })
}
/// Validate against canonical inventory inside an admission transaction.
pub fn validate_selection(db: &Connection, workspace: &str, selection: &Selection) -> Result<()> {
    selection.validate(&snapshot(db)?.inventory, workspace)?;
    Ok(())
}

/// Caller owns the transaction that creates the corresponding session.
pub fn insert_session_selection(
    db: &Connection,
    session: &str,
    selection: &Selection,
) -> Result<()> {
    db.execute(
        "INSERT INTO session_compute VALUES(?1,?2)",
        params![session, serde_json::to_string(selection)?],
    )?;
    Ok(())
}
pub fn session_selection(db: &Connection, id: &str) -> Result<Selection> {
    let document: Option<String> = db
        .query_row(
            "SELECT document FROM session_compute WHERE session_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    document
        .map(|s| serde_json::from_str(&s))
        .transpose()
        .map(|s| s.unwrap_or_default())
        .map_err(Into::into)
}
impl HostDatabase {
    pub fn compute_inventory(&self) -> Result<Snapshot> {
        self.with_connection(|db| snapshot(db))
    }
    pub fn edit_compute_inventory(&self, mutation: Mutation) -> Result<Snapshot> {
        if matches!(&mutation.edit, Edit::SaveContainer(container) if !container.hosts.is_empty()) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Choose one owning app server for a container.",
            )
            .into());
        }
        self.with_connection(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut saved = snapshot(&tx)?;
            if saved.revision != mutation.expected_revision {
                return Err(RevisionConflict.into());
            }
            if let Some(id) = container_edit_id(&mutation.edit) {
                tx.execute(
                    "DELETE FROM compute_peer_containers WHERE container_id=?1",
                    [id],
                )?;
            }
            persist_inventory(&tx, &mut saved, mutation.edit)?;
            tx.commit()?;
            Ok(saved)
        })
    }
    /// A Hive peer may update only the containers it provisioned here.
    pub fn sync_peer_container(&self, peer_id: &str, edit: Edit) -> Result<Snapshot> {
        self.with_connection(|db| {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut saved = snapshot(&tx)?;
            let id = container_edit_id(&edit).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "container edit required")
            })?;
            let owner: Option<String> = tx.query_row(
                "SELECT peer_id FROM compute_peer_containers WHERE container_id=?1",
                [&id], |row| row.get(0),
            ).optional()?;
            let exists = saved.inventory.containers.iter().any(|container| container.id.to_string() == id);
            if owner.as_deref().is_some_and(|owner| owner != peer_id)
                || owner.is_none() && exists
                || matches!(edit, Edit::RemoveContainer(_)) && owner.as_deref() != Some(peer_id)
            {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "container belongs to another owner").into());
            }
            persist_inventory(&tx, &mut saved, edit.clone())?;
            match edit {
                Edit::SaveContainer(_) => {
                    tx.execute("INSERT INTO compute_peer_containers VALUES(?1,?2) ON CONFLICT(container_id) DO UPDATE SET peer_id=excluded.peer_id", params![id, peer_id])?;
                }
                Edit::RemoveContainer(_) => {
                    tx.execute("DELETE FROM compute_peer_containers WHERE container_id=?1", [id])?;
                }
                _ => unreachable!(),
            }
            tx.commit()?;
            Ok(saved)
        })
    }
    pub fn session_compute(&self, id: &str) -> Result<Selection> {
        self.with_connection(|db| session_selection(db, id))
    }
}
fn container_edit_id(edit: &Edit) -> Option<String> {
    match edit {
        Edit::SaveContainer(container) => Some(container.id.to_string()),
        Edit::RemoveContainer(id) => Some(id.to_string()),
        _ => None,
    }
}
fn persist_inventory(tx: &Transaction<'_>, saved: &mut Snapshot, edit: Edit) -> Result<()> {
    saved.inventory.apply(edit)?;
    saved.inventory.validate()?;
    let document = serde_json::to_string(&saved.inventory)?;
    ensure!(document.len() <= MAX_INVENTORY_BYTES, "inventory too large");
    saved.revision = saved
        .revision
        .checked_add(1)
        .context("inventory revision overflow")?;
    tx.execute(
        "UPDATE compute_inventory SET revision=?1,document=?2 WHERE singleton=1",
        params![i64::try_from(saved.revision)?, document],
    )?;
    Ok(())
}
/// Saved in the same transaction as the first session turn and its automation.
pub struct SelectionCommit(Selection);
impl SelectionCommit {
    /// Validate at admission, before execution. Later inventory edits must not
    /// prevent the already admitted turn from saving its research activity.
    pub fn admit(db: &HostDatabase, workspace: &str, selection: Selection) -> Result<Self> {
        selection.validate(&db.compute_inventory()?.inventory, workspace)?;
        Ok(Self(selection))
    }
}
impl TurnExtension for SelectionCommit {
    fn commit(&self, tx: &rusqlite::Transaction<'_>, turn: &CommittedTurn<'_>) -> Result<()> {
        if turn.new_session {
            insert_session_selection(tx, &turn.session.id, &self.0)?;
        } else {
            ensure!(
                session_selection(tx, &turn.session.id)? == self.0,
                "session compute cannot change within a session"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
