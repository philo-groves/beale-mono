//! Bounded streaming filesystem primitives. No catalog, scheduling or credentials.
use anyhow::{Context, Result, ensure};
use beale_contracts::swarm::artifacts::{CHUNK_BYTES, Entry, MAX_ENTRIES, valid_manifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

pub fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let linked = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let linked = meta.file_type().is_symlink();
    ensure!(
        !linked && (meta.is_dir() || meta.is_file()),
        "artifact path is not a regular file or directory"
    );
    Ok(meta)
}
pub fn directory(path: &Path) -> Result<()> {
    if !path.try_exists()? {
        fs::create_dir(path)?;
    }
    ensure!(regular(path)?.is_dir(), "artifact directory required");
    Ok(())
}
/// Paths remain relative to the selected workspace, excluding runtime metadata.
pub fn resolve(root: &Path, path: &str, create_parents: bool) -> Result<PathBuf> {
    ensure!(
        path.is_empty() || beale_contracts::runner::workspace_path(path),
        "invalid artifact path"
    );
    ensure!(regular(root)?.is_dir(), "workspace directory required");
    let mut result = root.to_path_buf();
    let components: Vec<_> = path.split('/').filter(|s| !s.is_empty()).collect();
    for (index, component) in components.iter().enumerate() {
        result.push(component);
        if result.try_exists()? {
            regular(&result)?;
        } else if create_parents && index + 1 < components.len() {
            directory(&result)?;
        }
    }
    Ok(result)
}
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    serde_json::to_writer(&mut file, value)?;
    file.sync_all()?;
    // Each record is immutable. A retry must have identical content.
    match fs::hard_link(&temp, path) {
        Ok(()) => (),
        Err(error) if path.try_exists()? => {
            ensure!(
                fs::read(path)? == fs::read(&temp)?,
                "artifact recovery record conflict: {error}"
            );
        }
        Err(error) => return Err(error.into()),
    }
    fs::remove_file(temp)?;
    sync_parent(path)?;
    Ok(())
}
pub fn load<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    ensure!(
        regular(path)?.len() <= 32 * 1024 * 1024,
        "artifact metadata too large"
    );
    Ok(serde_json::from_reader(File::open(path)?)?)
}
pub fn sync_parent(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path.parent().context("artifact parent missing")?)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
pub fn digest(path: &Path) -> Result<String> {
    digest_checked(path, &|| Ok(()))
}
fn digest_checked(path: &Path, check: &dyn Fn() -> Result<()>) -> Result<String> {
    ensure!(regular(path)?.is_file(), "artifact file required");
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; CHUNK_BYTES];
    loop {
        check()?;
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub fn data(root: &Path, index: usize) -> PathBuf {
    root.join(format!("{index}.data"))
}
pub fn status(path: &Path) -> Result<u64> {
    if path.try_exists()? {
        let meta = regular(path)?;
        ensure!(meta.is_file(), "artifact file required");
        Ok(meta.len())
    } else {
        Ok(0)
    }
}
pub fn read(path: &Path, offset: u64, length: usize) -> Result<Vec<u8>> {
    ensure!(
        length <= CHUNK_BYTES
            && offset
                .checked_add(length as u64)
                .is_some_and(|end| end <= status(path).unwrap_or(0)),
        "invalid artifact range"
    );
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = vec![0; length];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}
/// Sync before acknowledging. Replayed chunks must match; partial writes resume
/// from the durable file length and final digests catch corruption.
pub fn write(path: &Path, size: u64, offset: u64, bytes: &[u8]) -> Result<u64> {
    ensure!(
        bytes.len() <= CHUNK_BYTES
            && offset
                .checked_add(bytes.len() as u64)
                .is_some_and(|end| end <= size),
        "invalid artifact chunk"
    );
    let received = status(path)?;
    ensure!(offset <= received, "artifact chunk has a gap");
    let overlap = (received - offset).min(bytes.len() as u64) as usize;
    if overlap > 0 {
        ensure!(
            read(path, offset, overlap)? == bytes[..overlap],
            "artifact chunk conflicts with durable bytes"
        );
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(&bytes[overlap..])?;
    file.sync_all()?;
    sync_parent(path)?;
    Ok(received.max(offset + bytes.len() as u64))
}

#[derive(Serialize, Deserialize)]
struct Inventory {
    source: String,
    entries: Vec<Candidate>,
}
#[derive(Serialize, Deserialize)]
struct Candidate {
    path: String,
    directory: bool,
    size: u64,
    modified: Option<std::time::SystemTime>,
    executable: bool,
}
fn enumerate(root: &Path, relative: &str, entries: &mut Vec<Candidate>) -> Result<()> {
    ensure!(
        entries.len() < MAX_ENTRIES,
        "artifact contains too many entries"
    );
    let path = resolve(root, relative, false)?;
    let meta = regular(&path)?;
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    entries.push(Candidate {
        path: relative.into(),
        directory: meta.is_dir(),
        size: if meta.is_file() { meta.len() } else { 0 },
        modified: meta.modified().ok(),
        executable,
    });
    if meta.is_dir() {
        let mut names = fs::read_dir(path)?
            .take(MAX_ENTRIES + 1)
            .map(|entry| {
                entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("artifact name is not UTF-8"))
            })
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            names.len() <= MAX_ENTRIES,
            "artifact contains too many entries"
        );
        names.sort();
        for name in names {
            if name == ".beale" || name == ".git" {
                continue;
            }
            let child = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            enumerate(root, &child, entries)?;
        }
    }
    Ok(())
}
/// Pin an explicit selection. Inventory and completed file copies survive a
/// restart; changed uncopied files fail instead of silently changing the snapshot.
pub fn capture(source: &Path, spool: &Path) -> Result<Vec<Entry>> {
    capture_checked(source, spool, || Ok(()))
}
pub fn capture_checked(
    source: &Path,
    spool: &Path,
    check: impl Fn() -> Result<()>,
) -> Result<Vec<Entry>> {
    check()?;
    directory(spool)?;
    if source.try_exists()? {
        regular(source)?;
    }
    let source = if source.try_exists()? {
        source.canonicalize()?
    } else {
        source
            .parent()
            .context("source parent missing")?
            .canonicalize()?
            .join(source.file_name().context("source name missing")?)
    };
    let inventory_path = spool.join("inventory.json");
    let inventory: Inventory = if inventory_path.try_exists()? {
        load(&inventory_path)?
    } else {
        let mut entries = Vec::new();
        if regular(&source)?.is_file() {
            let parent = source.parent().context("source parent missing")?;
            enumerate(
                parent,
                source
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("source name invalid")?,
                &mut entries,
            )?;
            entries[0].path.clear();
        } else {
            enumerate(&source, "", &mut entries)?;
        }
        let inventory = Inventory {
            source: source.to_str().context("source path invalid")?.into(),
            entries,
        };
        save(&inventory_path, &inventory)?;
        inventory
    };
    ensure!(
        Path::new(&inventory.source) == source,
        "artifact source changed"
    );
    let mut manifest = Vec::new();
    for (index, candidate) in inventory.entries.iter().enumerate() {
        check()?;
        let record = spool.join(format!("{index}.json"));
        if record.try_exists()? {
            let entry: Entry = load(&record)?;
            if !entry.directory {
                ensure!(
                    status(&data(spool, index))? == entry.size,
                    "snapshot data missing"
                );
            }
            manifest.push(entry);
            continue;
        }
        let path = if candidate.path.is_empty() {
            source.clone()
        } else {
            resolve(&source, &candidate.path, false)?
        };
        let before = regular(&path)?;
        ensure!(
            before.is_dir() == candidate.directory
                && (candidate.directory
                    || (before.len() == candidate.size
                        && before.modified().ok() == candidate.modified)),
            "artifact source changed during capture"
        );
        let mut entry = Entry {
            path: candidate.path.clone(),
            directory: candidate.directory,
            size: candidate.size,
            sha256: String::new(),
            executable: candidate.executable,
        };
        if !candidate.directory {
            let target = data(spool, index);
            let temp = spool.join(format!("{index}.part"));
            let mut input = File::open(&path)?;
            let mut output = File::create(&temp)?;
            let mut hash = Sha256::new();
            let mut buffer = vec![0; CHUNK_BYTES];
            let mut total = 0u64;
            loop {
                check()?;
                let count = input.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                total += count as u64;
                ensure!(total <= candidate.size, "artifact source grew");
                output.write_all(&buffer[..count])?;
                hash.update(&buffer[..count]);
            }
            let after = regular(&path)?;
            ensure!(
                total == candidate.size
                    && after.len() == candidate.size
                    && after.modified().ok() == candidate.modified,
                "artifact source changed during capture"
            );
            output.sync_all()?;
            drop(output);
            fs::rename(temp, &target)?;
            sync_parent(&target)?;
            entry.sha256 = format!("{:x}", hash.finalize());
        }
        save(&record, &entry)?;
        manifest.push(entry);
    }
    ensure!(valid_manifest(&manifest), "invalid artifact manifest");
    Ok(manifest)
}
pub fn verify(spool: &Path, entries: &[Entry]) -> Result<()> {
    verify_checked(spool, entries, &|| Ok(()))
}
pub fn verify_checked(
    spool: &Path,
    entries: &[Entry],
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    ensure!(valid_manifest(entries), "invalid artifact manifest");
    for (index, entry) in entries.iter().enumerate() {
        if !entry.directory {
            let path = data(spool, index);
            if entry.size == 0 && !path.try_exists()? {
                write(&path, 0, 0, &[])?;
            }
            ensure!(
                status(&path)? == entry.size && digest_checked(&path, check)? == entry.sha256,
                "artifact content digest mismatch"
            );
        }
    }
    Ok(())
}
/// Install a complete download by one rename. Never merge with existing content.
pub fn install(spool: &Path, entries: &[Entry], destination: &Path) -> Result<()> {
    verify(spool, entries)?;
    let ready = spool.join("ready");
    if destination.try_exists()? {
        ensure!(
            spool.join("install.json").try_exists()? && !ready.try_exists()?,
            "artifact destination already exists"
        );
        for entry in entries {
            let path = if entry.path.is_empty() {
                destination.to_path_buf()
            } else {
                resolve(destination, &entry.path, false)?
            };
            let meta = regular(&path)?;
            ensure!(
                meta.is_dir() == entry.directory
                    && (entry.directory
                        || (meta.len() == entry.size && digest(&path)? == entry.sha256)),
                "installed artifact changed"
            );
        }
        return Ok(());
    }
    for (index, entry) in entries.iter().enumerate() {
        let path = if entry.path.is_empty() {
            ready.clone()
        } else {
            resolve(&ready, &entry.path, true)?
        };
        if entry.directory {
            directory(&path)?;
        } else if !path.try_exists()? {
            fs::hard_link(data(spool, index), &path)?;
        }
        #[cfg(unix)]
        if !entry.directory {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                &path,
                fs::Permissions::from_mode(if entry.executable { 0o700 } else { 0o600 }),
            )?;
        }
    }
    save(
        &spool.join("install.json"),
        &destination.to_str().context("destination invalid")?,
    )?;
    // The harness owns this working directory. Check again immediately before rename.
    ensure!(
        !destination.try_exists()?,
        "artifact destination already exists"
    );
    fs::rename(&ready, destination)?;
    sync_parent(destination)?;
    Ok(())
}

#[cfg(test)]
mod tests;
