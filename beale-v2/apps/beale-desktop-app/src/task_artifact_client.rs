use beale_artifact_io as io;
use beale_contracts::swarm::artifacts::{self as artifact, client as wire};
use std::path::Path;

async fn json<T: serde::Serialize, R: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    path: &str,
    q: &T,
) -> Result<R, String> {
    let response = http
        .post(format!("{base}{path}"))
        .bearer_auth(token)
        .json(q)
        .send()
        .await
        .map_err(|_| "Artifact connection interrupted. Retry to resume.".to_owned())?;
    if response.status() != reqwest::StatusCode::OK
        || response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            != Some("application/json")
    {
        return Err("Artifact is unavailable for this task or workspace.".into());
    }
    let bytes = crate::fleet_connection::read_limited(response, wire::MAX_BYTES).await?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid artifact response.".into())
}
pub(crate) async fn list(q: &wire::List) -> Result<wire::Listed, String> {
    q.validate().map_err(str::to_owned)?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    let result: wire::Listed = json(&http, &base, &token, wire::LIST_PATH, q).await?;
    result.validate(q).map_err(str::to_owned)?;
    Ok(result)
}
pub(crate) async fn download(
    record: &crate::task_download_journal::Record,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let root = crate::task_download_journal::root()
        .map_err(|_| "Download journal unavailable.".to_owned())?;
    crate::task_download_journal::prepare(&root, record).map_err(|_| {
        "Could not save download recovery information. Check free disk space and retry.".to_owned()
    })?;
    let (http, base, token) = crate::fleet_connection::local_fleet_client().await?;
    resume_from(&http, &base, &token, &root, record, progress).await
}
async fn resume_from(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    root: &Path,
    record: &crate::task_download_journal::Record,
    progress: impl Fn(u64),
) -> Result<(), String> {
    use crate::task_download_journal as journal;
    let result = async {
        journal::prepare(root, record)?;
        let _lock = journal::lock(root, record)?;
        if !journal::is_complete(root, record)? {
            download_from(
                http,
                base,
                token,
                &record.item,
                &record.destination,
                &record.spool(),
                progress,
            )
            .await
            .map_err(anyhow::Error::msg)?;
        }
        journal::finish(root, record)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    result.map_err(|_|"Download interrupted. Check the connection, free disk space and destination, then resume. Saved progress survives restarting Desktop.".to_owned())
}
async fn download_from(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    item: &wire::Item,
    destination: &Path,
    spool: &Path,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let selection = item.selection();
    item.validate(&selection.workspace_id, &selection.task_id)
        .map_err(str::to_owned)?;
    let result = async {
        anyhow::ensure!(
            spool.parent() == destination.parent()
                && spool != destination
                && spool
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(".beale-download-")),
            "invalid download cache"
        );
        io::directory(spool)?;
        // The cache is tied to both immutable content and its chosen destination.
        io::save(&spool.join("selection.json"), &(item, destination))?;
        let mut entries = Vec::new();
        let mut offset = 0;
        loop {
            let q = wire::Manifest {
                selection: selection.clone(),
                offset,
            };
            let response: wire::ManifestPage = json(http, base, token, wire::MANIFEST_PATH, &q)
                .await
                .map_err(anyhow::Error::msg)?;
            response.validate(&q).map_err(anyhow::Error::msg)?;
            entries.extend(response.entries);
            if let Some(next) = response.next {
                offset = next;
            } else {
                break;
            }
        }
        anyhow::ensure!(
            artifact::valid_manifest(&entries)
                && entries.len() == item.artifact.entries as usize
                && entries[0].directory == item.directory
                && entries
                    .iter()
                    .try_fold(0u64, |sum, e| sum.checked_add(e.size))
                    == Some(item.artifact.bytes),
            "artifact manifest changed"
        );
        io::save(&spool.join("manifest.json"), &entries)?;
        anyhow::ensure!(
            !destination.try_exists()? || spool.join("install.json").try_exists()?,
            "destination already exists"
        );
        let mut received = 0;
        for (index, entry) in entries.iter().enumerate() {
            if entry.directory {
                continue;
            }
            let path = io::data(spool, index);
            let mut offset = io::status(&path)?;
            anyhow::ensure!(offset <= entry.size, "invalid local transfer offset");
            // A completed but corrupt cache file must not trap every subsequent retry.
            if offset > 0 && offset == entry.size && io::digest(&path)? != entry.sha256 {
                std::fs::remove_file(&path)?;
                offset = 0;
            }
            received += offset;
            progress(received);
            while offset < entry.size {
                let length = (entry.size - offset).min(artifact::CHUNK_BYTES as u64) as u32;
                let q = wire::Read {
                    selection: selection.clone(),
                    index: index as u32,
                    offset,
                    length,
                };
                let response = http
                    .post(format!("{base}{}", wire::READ_PATH))
                    .bearer_auth(token)
                    .json(&q)
                    .send()
                    .await?;
                anyhow::ensure!(
                    response.status() == reqwest::StatusCode::OK
                        && response
                            .headers()
                            .get(reqwest::header::CONTENT_TYPE)
                            .and_then(|v| v.to_str().ok())
                            == Some("application/octet-stream"),
                    "artifact download unavailable"
                );
                let bytes = crate::fleet_connection::read_limited(response, artifact::CHUNK_BYTES)
                    .await
                    .map_err(anyhow::Error::msg)?;
                anyhow::ensure!(bytes.len() == length as usize, "artifact chunk incomplete");
                io::write(&path, entry.size, offset, &bytes)?;
                offset += length as u64;
                received += length as u64;
                progress(received);
            }
        }
        io::install(spool, &entries, destination)?;
        Ok::<(), anyhow::Error>(())
    }
    .await;
    result.map_err(|_|"Download interrupted or content could not be installed. Check the connection, free disk space, and destination; Retry resumes saved bytes.".to_owned())?;
    Ok(())
}

#[cfg(test)]
#[path = "task_artifact_client_tests.rs"]
mod tests;
