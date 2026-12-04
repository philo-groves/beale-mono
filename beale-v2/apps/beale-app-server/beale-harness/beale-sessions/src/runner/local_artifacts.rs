//! Bounded artifact transfer on the selected host workspace, using canonical receipts.
use super::*;
use beale_artifact_io as io;
use beale_contracts::swarm::artifacts::*;
use std::path::Path;

async fn call(ports: &super::Ports, transfer: &Transfer, command: Command) -> Result<Response> {
    let command = if ports.control()? != Control::Continue {
        Command::Cancel
    } else {
        command
    };
    let response = ports
        .request(Request::SwarmArtifact(Operation {
            context: ports.context(uuid::Uuid::new_v4().to_string()),
            payload: Rpc {
                transfer_id: transfer.id.clone(),
                command,
            },
        }))
        .await?;
    ensure!(
        !matches!(response, Response::Error { .. }),
        "artifact transfer unavailable; durable progress retained"
    );
    Ok(response)
}
async fn transfer_inner(
    ports: &super::Ports,
    root: &Path,
    workspace: &Path,
    transfer: &Transfer,
) -> Result<Response> {
    ensure!(
        uuid::Uuid::parse_str(&transfer.id).is_ok()
            && beale_contracts::runner::workspace_path(&transfer.path),
        "invalid artifact transfer directive"
    );
    let probe = call(ports, transfer, Command::Probe).await?;
    if matches!(probe, Response::ToolResult(_)) {
        return Ok(probe);
    }
    ensure!(
        matches!(probe, Response::ArtifactTransferReply(Reply::Accepted)),
        "artifact transfer not admitted"
    );
    io::directory(root)?;
    let spool = root.join(&transfer.id);
    io::directory(&spool)?;
    io::save(&spool.join("transfer.json"), transfer)?;
    // A completed publication can be replayed before doing any local work.
    // Status/manifest responses are fresh and bytes never enter the tool journal.
    let entries = if transfer.upload {
        let source = match io::resolve(workspace, &transfer.path, false) {
            Ok(path) => path,
            Err(_) => {
                return call(
                    ports,
                    transfer,
                    Command::Failed {
                        reason: TransferFailure::SourceUnavailable,
                    },
                )
                .await;
            }
        };
        let capture_spool = spool.clone();
        let journal = ports.proxy.journal.clone();
        let assignment = ports.assignment.clone();
        let captured = tokio::task::spawn_blocking(move || {
            io::capture_checked(&source, &capture_spool, || {
                let stopped = journal
                    .controls(HOST_RUNNER)?
                    .iter()
                    .any(|(lease, control)| {
                        lease == &assignment.lease && *control != Control::Continue
                    });
                ensure!(!stopped, "host artifact capture stopped");
                Ok(())
            })
        })
        .await?;
        let entries = match captured {
            Ok(entries) => entries,
            Err(_) => {
                return call(
                    ports,
                    transfer,
                    Command::Failed {
                        reason: TransferFailure::SourceUnavailable,
                    },
                )
                .await;
            }
        };
        for (index, entry) in entries.iter().enumerate() {
            let response = call(
                ports,
                transfer,
                Command::Entry {
                    index: index as u32,
                    entry: entry.clone(),
                },
            )
            .await?;
            if matches!(response, Response::ToolResult(_)) {
                return Ok(response);
            }
            ensure!(
                matches!(response, Response::ArtifactTransferReply(Reply::Accepted)),
                "manifest entry not acknowledged"
            );
        }
        let response = call(
            ports,
            transfer,
            Command::Seal {
                count: entries.len() as u32,
            },
        )
        .await?;
        if matches!(response, Response::ToolResult(_)) {
            return Ok(response);
        }
        ensure!(
            matches!(response, Response::ArtifactTransferReply(Reply::Accepted)),
            "manifest not acknowledged"
        );
        entries
    } else {
        let mut entries = Vec::new();
        let mut offset = 0;
        loop {
            let response = call(ports, transfer, Command::Manifest { offset }).await?;
            if matches!(response, Response::ToolResult(_)) {
                return Ok(response);
            }
            let Response::ArtifactTransferReply(Reply::Manifest {
                entries: page,
                next,
            }) = response
            else {
                anyhow::bail!("manifest unavailable");
            };
            ensure!(
                page.len() <= PAGE_SIZE && entries.len() + page.len() <= MAX_ENTRIES,
                "manifest exceeds bounds"
            );
            entries.extend(page);
            if let Some(next) = next {
                ensure!(
                    next as usize == entries.len() && next > offset,
                    "manifest cursor invalid"
                );
                offset = next;
            } else {
                break;
            }
        }
        ensure!(valid_manifest(&entries), "invalid artifact manifest");
        io::save(&spool.join("manifest.json"), &entries)?;
        entries
    };
    for (index, entry) in entries.iter().enumerate() {
        if entry.directory {
            continue;
        }
        let path = io::data(&spool, index);
        let mut offset = if transfer.upload {
            let response = call(
                ports,
                transfer,
                Command::Status {
                    index: index as u32,
                },
            )
            .await?;
            if matches!(response, Response::ToolResult(_)) {
                return Ok(response);
            }
            let Response::ArtifactTransferReply(Reply::Status { received }) = response else {
                anyhow::bail!("upload status unavailable");
            };
            received
        } else {
            io::status(&path)?
        };
        ensure!(offset <= entry.size, "artifact transfer offset invalid");
        while offset < entry.size {
            let length = (entry.size - offset).min(CHUNK_BYTES as u64) as usize;
            let response = if transfer.upload {
                call(
                    ports,
                    transfer,
                    Command::Write {
                        index: index as u32,
                        offset,
                        bytes: io::read(&path, offset, length)?,
                    },
                )
                .await?
            } else {
                call(
                    ports,
                    transfer,
                    Command::Read {
                        index: index as u32,
                        offset,
                        length: length as u32,
                    },
                )
                .await?
            };
            if matches!(response, Response::ToolResult(_)) {
                return Ok(response);
            }
            if transfer.upload {
                ensure!(
                    matches!(response,Response::ArtifactTransferReply(Reply::Status{received}) if received==offset+length as u64),
                    "upload chunk not acknowledged"
                );
            } else {
                let Response::ArtifactTransferReply(Reply::Bytes {
                    offset: received,
                    bytes,
                }) = response
                else {
                    anyhow::bail!("download chunk unavailable");
                };
                ensure!(
                    received == offset && bytes.len() == length,
                    "download chunk mismatch"
                );
                io::write(&path, entry.size, offset, &bytes)?;
            }
            offset += length as u64;
        }
    }
    if !transfer.upload {
        let destination = match io::resolve(workspace, &transfer.path, true) {
            Ok(path) => path,
            Err(_) => {
                return call(
                    ports,
                    transfer,
                    Command::Failed {
                        reason: TransferFailure::DestinationUnavailable,
                    },
                )
                .await;
            }
        };
        let install_spool = spool.clone();
        if tokio::task::spawn_blocking(move || io::install(&install_spool, &entries, &destination))
            .await?
            .is_err()
        {
            return call(
                ports,
                transfer,
                Command::Failed {
                    reason: TransferFailure::DestinationUnavailable,
                },
            )
            .await;
        }
    }
    let response = call(ports, transfer, Command::Commit).await?;
    ensure!(
        matches!(response, Response::ToolResult(_)),
        "artifact publication acknowledgement unavailable"
    );
    Ok(response)
}

/// Remove only the private transfer cache after a canonical acknowledgement.
/// Failed/unknown transfers retain their durable progress for reconciliation.
pub(super) async fn run(ports: &super::Ports, transfer: &Transfer) -> Result<Response> {
    let (workspace, root) = ports.proxy.backend.host_paths(&ports.assignment)?;
    let response = transfer_inner(ports, &root, &workspace, transfer).await?;
    if matches!(response, Response::ToolResult(_)) && uuid::Uuid::parse_str(&transfer.id).is_ok() {
        let path = root.join(&transfer.id);
        if path.try_exists()? {
            io::regular(&path)?;
            let _ = std::fs::remove_dir_all(path);
        }
    }
    Ok(response)
}
