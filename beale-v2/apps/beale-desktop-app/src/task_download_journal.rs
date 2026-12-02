//! Desktop-local transfer recovery. Canonical artifacts remain on the app server.
use anyhow::{Context, Result, ensure};
use beale_artifact_io as io;
use beale_contracts::swarm::artifacts::{self as artifact, client as wire};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    version: u32,
    pub id: uuid::Uuid,
    pub item: wire::Item,
    pub destination: PathBuf,
}
impl Record {
    pub fn new(item: wire::Item, destination: PathBuf) -> Self {
        Self {
            version: 1,
            id: uuid::Uuid::new_v4(),
            item,
            destination,
        }
    }
    pub fn spool(&self) -> PathBuf {
        self.destination
            .with_file_name(format!(".beale-download-{}", self.id))
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1
                && self.destination.is_absolute()
                && self.destination.file_name().is_some(),
            "invalid download record"
        );
        let selection = self.item.selection();
        selection.validate().map_err(anyhow::Error::msg)?;
        self.item
            .validate(&selection.workspace_id, &selection.task_id)
            .map_err(anyhow::Error::msg)
    }
}
pub(crate) fn root() -> Result<PathBuf> {
    let home = if let Some(path) = std::env::var_os("BEALE_V2_HOME") {
        PathBuf::from(path)
    } else {
        PathBuf::from(
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .context("Home directory unavailable")?,
        )
        .join(".beale")
        .join("v2")
    };
    Ok(home.join("desktop-artifact-downloads"))
}
fn path(root: &Path, record: &Record) -> PathBuf {
    root.join(format!("{}.json", record.id))
}
fn completed(root: &Path, record: &Record) -> PathBuf {
    root.join(format!("{}.done", record.id))
}

/// Persist the destination and immutable selection before any network or file effects.
pub(crate) fn prepare(root: &Path, record: &Record) -> Result<()> {
    record.validate()?;
    fs::create_dir_all(root)?;
    ensure!(io::regular(root)?.is_dir(), "invalid download journal");
    io::save(&path(root, record), record)
}
pub(crate) fn lock(root: &Path, record: &Record) -> Result<fs::File> {
    let locks = root.join("locks");
    io::directory(&locks)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(locks.join(record.id.to_string()))?;
    file.try_lock()
        .context("Download is already active in another Desktop process")?;
    Ok(file)
}
pub(crate) fn is_complete(root: &Path, record: &Record) -> Result<bool> {
    let marker = completed(root, record);
    if !marker.try_exists()? {
        return Ok(false);
    }
    let saved: Record = io::load(&marker)?;
    ensure!(&saved == record, "download completion conflict");
    Ok(true)
}
/// The completion receipt precedes cache deletion, making a lost UI acknowledgement recoverable.
pub(crate) fn finish(root: &Path, record: &Record) -> Result<()> {
    io::save(&completed(root, record), record)?;
    cleanup(root, record)
}
fn cleanup(root: &Path, record: &Record) -> Result<()> {
    let spool = record.spool();
    if spool.try_exists()? {
        ensure!(io::regular(&spool)?.is_dir(), "invalid download cache");
        // Cleanup can itself be interrupted after removing the selection file.
        // The durable completion receipt still owns this exact generated cache.
        ensure!(is_complete(root, record)?, "download completion missing");
        let selection = spool.join("selection.json");
        if selection.try_exists()? {
            let saved: (wire::Item, PathBuf) = io::load(&selection)?;
            ensure!(
                saved == (record.item.clone(), record.destination.clone()),
                "download cache ownership mismatch"
            );
        }
        fs::remove_dir_all(&spool)?;
        io::sync_parent(&spool)?;
    }
    let journal = path(root, record);
    if journal.try_exists()? {
        fs::remove_file(&journal)?;
        io::sync_parent(&journal)?;
    }
    let marker = completed(root, record);
    if marker.try_exists()? {
        fs::remove_file(&marker)?;
        io::sync_parent(&marker)?;
    }
    Ok(())
}

pub(crate) struct Recovered {
    pub record: Record,
    pub received: u64,
}
/// Scan only Desktop's journal. Missing/offline destination volumes retain their records.
pub(crate) fn recover(root: &Path, workspace: &str, task: &str) -> Result<Vec<Recovered>> {
    if !root.try_exists()? {
        return Ok(vec![]);
    }
    ensure!(io::regular(root)?.is_dir(), "invalid download journal");
    let mut found = vec![];
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if !matches!(
            path.extension().and_then(|v| v.to_str()),
            Some("json" | "done")
        ) {
            continue;
        }
        // A damaged record cannot prevent other transfers from recovering or trigger deletion.
        let Ok(record) = io::load::<Record>(&path) else {
            continue;
        };
        if record.validate().is_err()
            || path.file_stem().and_then(|v| v.to_str()) != Some(record.id.to_string().as_str())
        {
            continue;
        }
        let p = &record.item.artifact.provenance;
        if p.workspace_id != workspace || p.task_id.as_deref() != Some(task) {
            continue;
        }
        if matches!(is_complete(root, &record), Ok(true)) {
            if let Ok(_lock) = lock(root, &record) {
                let _ = cleanup(root, &record);
            }
            continue;
        }
        let received = progress(&record).unwrap_or(0);
        found.push(Recovered { record, received });
    }
    Ok(found)
}
fn progress(record: &Record) -> Result<u64> {
    let spool = record.spool();
    ensure!(io::regular(&spool)?.is_dir(), "download cache unavailable");
    let saved: (wire::Item, PathBuf) = io::load(&spool.join("selection.json"))?;
    ensure!(
        saved == (record.item.clone(), record.destination.clone()),
        "download cache mismatch"
    );
    let entries: Vec<artifact::Entry> = io::load(&spool.join("manifest.json"))?;
    ensure!(
        artifact::valid_manifest(&entries)
            && entries.len() == record.item.artifact.entries as usize,
        "invalid cached manifest"
    );
    entries
        .iter()
        .enumerate()
        .try_fold(0u64, |total, (index, entry)| {
            let size = if entry.directory {
                0
            } else {
                io::status(&io::data(&spool, index))?
            };
            ensure!(size <= entry.size, "invalid cached size");
            total.checked_add(size).context("download size overflow")
        })
}
