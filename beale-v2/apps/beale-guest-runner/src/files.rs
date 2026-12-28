use crate::{
    context,
    journal::{Journal, hash},
    transport::Client,
};
use anyhow::{Context, Result, ensure};
use beale_contracts::runner::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
};

fn linked(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}
pub fn regular_directory(path: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && !linked(&metadata),
        "guest directory is not a regular directory"
    );
    Ok(())
}
pub fn regular_file(path: &Path) -> Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_file() && !linked(&metadata),
        "guest file is not a regular file"
    );
    Ok(())
}
fn directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => regular_directory(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(path)?;
            regular_directory(path)
        }
        Err(error) => Err(error.into()),
    }
}
fn destination(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(
        beale_contracts::plugins::relative_path(relative),
        "invalid resource destination"
    );
    regular_directory(root)?;
    let mut path = root.to_path_buf();
    let parts = relative.split('/').collect::<Vec<_>>();
    for part in &parts[..parts.len() - 1] {
        path.push(part);
        directory(&path)?;
    }
    path.push(parts[parts.len() - 1]);
    match std::fs::symlink_metadata(&path) {
        Ok(_) => regular_file(&path)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(path)
}
pub fn workspace(journal: &Journal, assignment: &Assignment) -> Result<PathBuf> {
    let base = journal
        .root()
        .parent()
        .context("guest state parent missing")?
        .join("workspaces");
    directory(&base)?;
    let root = base.join(hash(assignment.lease.assignment_id.as_bytes()));
    directory(&root)?;
    let workspace = root.join("workspace");
    directory(&workspace)?;
    Ok(workspace)
}

/// Resolve an already materialized execution workspace without creating files.
pub fn inspection_workspace(journal: &Journal, assignment: &Assignment) -> Result<PathBuf> {
    let path = journal
        .root()
        .parent()
        .context("guest state parent missing")?
        .join("workspaces")
        .join(hash(assignment.lease.assignment_id.as_bytes()))
        .join("workspace");
    ensure!(path.is_dir(), "guest workspace unavailable");
    Ok(path)
}
pub async fn materialize(
    client: &Client,
    journal: &Journal,
    assignment: &Assignment,
) -> Result<PathBuf> {
    let ready = journal.assignment(assignment)?;
    let root = workspace(journal, assignment)?;
    if ready {
        return Ok(root);
    }
    validate_resources(&assignment.files, &assignment.plugins).map_err(anyhow::Error::msg)?;
    for file in &assignment.files {
        install(
            client,
            assignment,
            &root,
            &file.path,
            &file.blob,
            file.executable,
        )
        .await?;
    }
    let metadata = root.join(".beale");
    directory(&metadata)?;
    let plugins = root.join(GUEST_PLUGIN_DIRECTORY);
    directory(&plugins)?;
    for plugin in &assignment.plugins {
        let base = plugins.join(&plugin.plugin);
        directory(&base)?;
        for file in &plugin.files {
            install(
                client,
                assignment,
                &base,
                &file.path,
                &Blob {
                    sha256: file.sha256.clone(),
                    size: file.size,
                },
                file.executable,
            )
            .await?;
        }
    }
    journal.materialized(&assignment.lease.assignment_id)?;
    Ok(root)
}
async fn install(
    client: &Client,
    assignment: &Assignment,
    root: &Path,
    path: &str,
    blob: &Blob,
    executable: bool,
) -> Result<()> {
    let path = destination(root, path)?;
    let mut bytes = Vec::with_capacity(blob.size as usize);
    while (bytes.len() as u64) < blob.size {
        let length = (blob.size - bytes.len() as u64).min(MAX_BLOB_CHUNK_BYTES as u64) as u32;
        let response = client
            .call(Request::ReadBlob(Operation {
                context: context(assignment, uuid::Uuid::new_v4().to_string()),
                payload: BlobRange {
                    blob: blob.clone(),
                    offset: bytes.len() as u64,
                    length,
                },
            }))
            .await?;
        let Response::Blob(chunk) = response else {
            anyhow::bail!("workspace blob unavailable");
        };
        ensure!(
            chunk.blob == *blob
                && chunk.offset == bytes.len() as u64
                && chunk.bytes.len() == length as usize,
            "workspace blob range mismatch"
        );
        bytes.extend(chunk.bytes);
    }
    ensure!(
        bytes.len() as u64 == blob.size && hash(&bytes) == blob.sha256,
        "workspace blob digest mismatch"
    );
    let temporary = path.with_file_name(format!(".beale-stage-{}", uuid::Uuid::new_v4()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            &temporary,
            std::fs::Permissions::from_mode(if executable { 0o755 } else { 0o644 }),
        )?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    std::fs::rename(&temporary, &path)?;
    #[cfg(unix)]
    std::fs::File::open(path.parent().context("resource parent missing")?)?.sync_all()?;
    Ok(())
}

/// Explicit candidate publication for Swarm/feature adapters. Merely creating
/// a guest file does not implicitly accept it into canonical research storage.
pub async fn publish_candidate(
    client: &Client,
    assignment: &Assignment,
    candidate: ArtifactCandidate,
    bytes: &[u8],
    publication_id: &str,
) -> Result<Response> {
    ensure!(
        candidate.blob.size == bytes.len() as u64 && hash(bytes) == candidate.blob.sha256,
        "candidate digest mismatch"
    );
    for (index, chunk) in bytes.chunks(MAX_BLOB_CHUNK_BYTES).enumerate() {
        let response = client
            .call(Request::WriteBlob(Operation {
                context: context(assignment, format!("{publication_id}-chunk-{index}")),
                payload: BlobChunk {
                    blob: candidate.blob.clone(),
                    offset: (index * MAX_BLOB_CHUNK_BYTES) as u64,
                    bytes: chunk.to_vec(),
                },
            }))
            .await?;
        ensure!(
            matches!(response, Response::BlobStored { .. }),
            "candidate upload failed"
        );
    }
    if bytes.is_empty() {
        let response = client
            .call(Request::WriteBlob(Operation {
                context: context(assignment, format!("{publication_id}-empty")),
                payload: BlobChunk {
                    blob: candidate.blob.clone(),
                    offset: 0,
                    bytes: vec![],
                },
            }))
            .await?;
        ensure!(
            matches!(response, Response::BlobStored { complete: true, .. }),
            "empty candidate upload failed"
        );
    }
    client
        .call(Request::PublishArtifact(Operation {
            context: context(assignment, publication_id.into()),
            payload: candidate,
        }))
        .await
}
