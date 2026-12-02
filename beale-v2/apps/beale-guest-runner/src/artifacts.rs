//! Transport and local filesystem adapter; Swarm policy stays on the app server.
use crate::{context, journal::Journal, transport::Client};
use anyhow::{Result, ensure};
use beale_artifact_io as io;
use beale_contracts::{runner::*, swarm::artifacts::*};
use std::path::Path;

async fn call(
    client: &Client,
    assignment: &Assignment,
    transfer: &Transfer,
    command: Command,
) -> Result<Response> {
    client.wait_connected(assignment).await?;
    let command = if client.state.borrow().control(assignment) != Control::Continue {
        Command::Cancel
    } else {
        command
    };
    let response = client
        .call(Request::SwarmArtifact(Operation {
            context: context(assignment, uuid::Uuid::new_v4().to_string()),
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
    client: &Client,
    journal: &Journal,
    assignment: &Assignment,
    workspace: &Path,
    transfer: &Transfer,
) -> Result<Response> {
    ensure!(
        uuid::Uuid::parse_str(&transfer.id).is_ok()
            && beale_contracts::runner::workspace_path(&transfer.path),
        "invalid artifact transfer directive"
    );
    let probe = call(client, assignment, transfer, Command::Probe).await?;
    if matches!(probe, Response::ToolResult(_)) {
        return Ok(probe);
    }
    ensure!(
        matches!(probe, Response::ArtifactTransferReply(Reply::Accepted)),
        "artifact transfer not admitted"
    );
    let root = journal.root().join("artifact-transfers");
    io::directory(&root)?;
    let spool = root.join(&transfer.id);
    io::directory(&spool)?;
    io::save(&spool.join("transfer.json"), transfer)?;
    // A completed publication can be replayed before doing any local work.
    // Status/manifest responses are fresh and bytes never enter the tool journal.
    let entries = if transfer.upload {
        client.wait_connected(assignment).await?;
        let source = match io::resolve(workspace, &transfer.path, false) {
            Ok(path) => path,
            Err(_) => {
                return call(
                    client,
                    assignment,
                    transfer,
                    Command::Failed {
                        reason: TransferFailure::SourceUnavailable,
                    },
                )
                .await;
            }
        };
        let entries = loop {
            let capture_spool = spool.clone();
            let source = source.clone();
            let live = client.state.clone();
            let assigned = assignment.clone();
            let capture = tokio::task::spawn_blocking(move || {
                io::capture_checked(&source, &capture_spool, || {
                    let state = live.borrow();
                    ensure!(
                        state.control(&assigned) == Control::Continue
                            && state
                                .assignments
                                .get(&assigned.lease.assignment_id)
                                .is_some_and(|a| a.lease == assigned.lease
                                    && a.config_revision == assigned.config_revision
                                    && a.lease_expires_at_ms > crate::now()),
                        "artifact capture paused"
                    );
                    Ok(())
                })
            })
            .await?;
            match capture {
                Ok(entries) => break entries,
                Err(_) if client.state.borrow().control(assignment) != Control::Continue => {
                    return call(client, assignment, transfer, Command::Cancel).await;
                }
                Err(_) if !client.state.borrow().connected => {
                    client.wait_connected(assignment).await?;
                }
                Err(_) => {
                    return call(
                        client,
                        assignment,
                        transfer,
                        Command::Failed {
                            reason: TransferFailure::SourceUnavailable,
                        },
                    )
                    .await;
                }
            }
        };
        for (index, entry) in entries.iter().enumerate() {
            let response = call(
                client,
                assignment,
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
            client,
            assignment,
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
            let response = call(client, assignment, transfer, Command::Manifest { offset }).await?;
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
                client,
                assignment,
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
                    client,
                    assignment,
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
                    client,
                    assignment,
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
                    client,
                    assignment,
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
                client,
                assignment,
                transfer,
                Command::Failed {
                    reason: TransferFailure::DestinationUnavailable,
                },
            )
            .await;
        }
    }
    let response = call(client, assignment, transfer, Command::Commit).await?;
    ensure!(
        matches!(response, Response::ToolResult(_)),
        "artifact publication acknowledgement unavailable"
    );
    Ok(response)
}

/// Remove only the private transfer cache after a canonical acknowledgement.
/// Failed/unknown transfers retain their durable progress for reconciliation.
pub async fn run(
    client: &Client,
    journal: &Journal,
    assignment: &Assignment,
    workspace: &Path,
    transfer: &Transfer,
) -> Result<Response> {
    let response = transfer_inner(client, journal, assignment, workspace, transfer).await?;
    if matches!(response, Response::ToolResult(_)) && uuid::Uuid::parse_str(&transfer.id).is_ok() {
        let path = journal.root().join("artifact-transfers").join(&transfer.id);
        if path.try_exists()? {
            io::regular(&path)?;
            let _ = std::fs::remove_dir_all(path);
        }
    }
    Ok(response)
}
