//! Swarm-owned catalog and resumable filesystem transfer wire contracts.
pub mod client;
use serde::{Deserialize, Serialize};

pub const CAPABILITY: &str = "swarm-artifacts.v1";
pub const CHUNK_BYTES: usize = 1024 * 1024;
pub const MAX_ENTRIES: usize = 16_384;
pub const PAGE_SIZE: usize = 100;
pub const LIST: &str = "swarm_artifact_list";
pub const BROWSE: &str = "swarm_workspace_list";
pub const FETCH: &str = "swarm_artifact_fetch";
pub const PUBLISH: &str = "swarm_artifact_publish";

pub fn transfer_tool(name: &str) -> bool {
    matches!(name, FETCH | PUBLISH)
}
pub fn owns_tool(name: &str) -> bool {
    matches!(name, LIST | BROWSE | FETCH | PUBLISH)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Empty for the selected root. All other names are portable relative paths.
    pub path: String,
    pub directory: bool,
    pub size: u64,
    pub sha256: String,
    pub executable: bool,
}
impl Entry {
    pub fn valid(&self) -> bool {
        (self.path.is_empty() || crate::runner::workspace_path(&self.path))
            && if self.directory {
                self.size == 0 && self.sha256.is_empty() && !self.executable
            } else {
                self.size <= i64::MAX as u64 && crate::plugins::digest(&self.sha256)
            }
    }
}
pub fn valid_manifest(entries: &[Entry]) -> bool {
    let mut paths = std::collections::HashMap::new();
    if entries.is_empty() || entries.len() > MAX_ENTRIES || !entries[0].path.is_empty() {
        return false;
    }
    for entry in entries {
        if !entry.valid()
            || paths
                .insert(entry.path.to_lowercase(), entry.directory)
                .is_some()
        {
            return false;
        }
        if !entry.path.is_empty() {
            let parent = entry.path.rsplit_once('/').map_or("", |p| p.0);
            if paths.get(&parent.to_lowercase()) != Some(&true) {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    pub path: String,
    pub name: String,
    pub description: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Artifact,
    Workspace,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    pub source: Source,
    pub reference: String,
    pub destination: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub cursor: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Browse {
    pub path: String,
    pub cursor: String,
}

/// Validate model arguments at the feature boundary, before admitting an intent.
pub fn valid_arguments(name: &str, value: &serde_json::Value) -> bool {
    match name {
        PUBLISH => serde_json::from_value::<Publish>(value.clone()).is_ok_and(|p| {
            crate::runner::workspace_path(&p.path)
                && !p.name.trim().is_empty()
                && p.name.len() <= 160
                && p.description.len() <= 4096
        }),
        FETCH => serde_json::from_value::<Fetch>(value.clone()).is_ok_and(|p| {
            crate::runner::workspace_path(&p.destination)
                && match p.source {
                    Source::Artifact => crate::runner::valid_id(
                        p.reference
                            .strip_prefix("artifact:")
                            .unwrap_or(&p.reference),
                    ),
                    Source::Workspace => crate::runner::workspace_path(&p.reference),
                }
        }),
        LIST => serde_json::from_value::<Query>(value.clone())
            .is_ok_and(|p| p.cursor.is_empty() || crate::runner::valid_id(&p.cursor)),
        BROWSE => serde_json::from_value::<Browse>(value.clone()).is_ok_and(|p| {
            (p.path.is_empty() || crate::runner::workspace_path(&p.path)) && p.cursor.len() <= 512
        }),
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub workspace_id: String,
    pub run_id: String,
    pub agent_id: String,
    pub assignment_id: String,
    pub operation_id: String,
    pub task_id: Option<String>,
    pub attempt_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub id: String,
    pub evidence_ref: String,
    pub name: String,
    pub description: String,
    pub provenance: Provenance,
    pub source: Source,
    pub source_path: String,
    pub entries: u32,
    pub bytes: u64,
    pub created_at_ms: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub id: String,
    pub operation_id: String,
    pub upload: bool,
    pub path: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Probe,
    Cancel,
    Failed {
        reason: TransferFailure,
    },
    Entry {
        index: u32,
        entry: Entry,
    },
    Seal {
        count: u32,
    },
    Manifest {
        offset: u32,
    },
    Status {
        index: u32,
    },
    Write {
        index: u32,
        offset: u64,
        bytes: Vec<u8>,
    },
    Read {
        index: u32,
        offset: u64,
        length: u32,
    },
    Commit,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rpc {
    pub transfer_id: String,
    pub command: Command,
}
impl Rpc {
    pub fn valid(&self) -> bool {
        if !crate::runner::valid_id(&self.transfer_id) {
            return false;
        }
        match &self.command {
            Command::Entry { index, entry } => (*index as usize) < MAX_ENTRIES && entry.valid(),
            Command::Seal { count } => *count > 0 && *count as usize <= MAX_ENTRIES,
            Command::Write {
                index,
                offset,
                bytes,
            } => {
                (*index as usize) < MAX_ENTRIES
                    && !bytes.is_empty()
                    && bytes.len() <= CHUNK_BYTES
                    && offset.checked_add(bytes.len() as u64).is_some()
            }
            Command::Read {
                index,
                offset,
                length,
            } => {
                (*index as usize) < MAX_ENTRIES
                    && *length > 0
                    && *length as usize <= CHUNK_BYTES
                    && offset.checked_add(u64::from(*length)).is_some()
            }
            Command::Status { index } => (*index as usize) < MAX_ENTRIES,
            Command::Manifest { offset } => *offset as usize <= MAX_ENTRIES,
            Command::Commit | Command::Probe | Command::Cancel | Command::Failed { .. } => true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferFailure {
    SourceUnavailable,
    DestinationUnavailable,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Accepted,
    Manifest {
        entries: Vec<Entry>,
        next: Option<u32>,
    },
    Status {
        received: u64,
    },
    Bytes {
        offset: u64,
        bytes: Vec<u8>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifests_and_64_bit_ranges_are_validated() {
        let file = Entry {
            path: "".into(),
            directory: false,
            size: 5 << 30,
            sha256: "a".repeat(64),
            executable: false,
        };
        assert!(valid_manifest(std::slice::from_ref(&file)));
        assert!(
            Rpc {
                transfer_id: "example-transfer".into(),
                command: Command::Read {
                    index: 0,
                    offset: 4 << 30,
                    length: CHUNK_BYTES as u32
                }
            }
            .valid()
        );
        let mut child = file.clone();
        child.path = "../private".into();
        assert!(!valid_manifest(&[file.clone(), child.clone()]));
        child.path = "child".into();
        assert!(!valid_manifest(&[file, child]));
        assert!(
            !Rpc {
                transfer_id: "example".into(),
                command: Command::Read {
                    index: 0,
                    offset: u64::MAX,
                    length: 1
                }
            }
            .valid()
        );
    }
}
