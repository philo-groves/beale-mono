//! Operator-facing access to accepted task artifacts. No guest lease is required.
use super::*;
pub const VERSION: u32 = 1;
pub const LIST_PATH: &str = "/v1/swarm/tasks/artifacts";
pub const MANIFEST_PATH: &str = "/v1/swarm/tasks/artifacts/manifest";
pub const READ_PATH: &str = "/v1/swarm/tasks/artifacts/read";
pub const MAX_BYTES: usize = 1024 * 1024;
pub const LIMIT: usize = 20;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub version: u32,
    pub workspace_id: String,
    pub task_id: String,
    pub artifact_id: String,
}
impl Selection {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version == VERSION
            && [&self.workspace_id, &self.task_id, &self.artifact_id]
                .iter()
                .all(|s| crate::swarm::identifier(s))
        {
            Ok(())
        } else {
            Err("invalid artifact selection")
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub version: u32,
    pub workspace_id: String,
    pub task_id: String,
    pub after: String,
}
impl List {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version == VERSION
            && crate::swarm::identifier(&self.workspace_id)
            && crate::swarm::identifier(&self.task_id)
            && (self.after.is_empty() || crate::swarm::identifier(&self.after))
        {
            Ok(())
        } else {
            Err("invalid artifact query")
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub artifact: Artifact,
    pub directory: bool,
    pub file_name: String,
    pub agent_label: String,
}
impl Item {
    pub fn validate(&self, workspace: &str, task: &str) -> Result<(), &'static str> {
        let a = &self.artifact;
        let p = &a.provenance;
        if p.workspace_id != workspace
            || p.task_id.as_deref() != Some(task)
            || p.attempt_id
                .as_ref()
                .is_none_or(|s| !crate::swarm::identifier(s))
            || ![
                &a.id,
                &p.agent_id,
                &p.run_id,
                &p.assignment_id,
                &p.operation_id,
            ]
            .iter()
            .all(|s| crate::swarm::identifier(s))
            || a.evidence_ref != format!("artifact:{}", a.id)
            || a.entries == 0
            || a.entries as usize > MAX_ENTRIES
            || a.name.len() > 512
            || a.description.len() > 4096
            || !crate::runner::workspace_path(&self.file_name)
            || self.file_name.contains('/')
            || self.agent_label.len() > 256
        {
            return Err("invalid artifact ownership or metadata");
        }
        Ok(())
    }
    pub fn selection(&self) -> Selection {
        Selection {
            version: VERSION,
            workspace_id: self.artifact.provenance.workspace_id.clone(),
            task_id: self.artifact.provenance.task_id.clone().unwrap_or_default(),
            artifact_id: self.artifact.id.clone(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub version: u32,
    pub workspace_id: String,
    pub task_id: String,
    pub items: Vec<Item>,
    pub next: Option<String>,
}
impl Listed {
    pub fn validate(&self, q: &List) -> Result<(), &'static str> {
        q.validate()?;
        if self.version != VERSION
            || self.workspace_id != q.workspace_id
            || self.task_id != q.task_id
            || self.items.len() > LIMIT
            || self.items.first().is_some_and(|i| i.artifact.id <= q.after)
            || self
                .items
                .windows(2)
                .any(|p| p[0].artifact.id >= p[1].artifact.id)
            || self
                .next
                .as_ref()
                .is_some_and(|n| self.items.last().map(|i| &i.artifact.id) != Some(n))
        {
            return Err("invalid artifact page");
        }
        for item in &self.items {
            item.validate(&q.workspace_id, &q.task_id)?;
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub selection: Selection,
    pub offset: u32,
}
impl Manifest {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.selection.validate()?;
        if self.offset as usize > MAX_ENTRIES {
            return Err("invalid manifest offset");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestPage {
    pub selection: Selection,
    pub offset: u32,
    pub entries: Vec<Entry>,
    pub next: Option<u32>,
}
impl ManifestPage {
    pub fn validate(&self, q: &Manifest) -> Result<(), &'static str> {
        q.validate()?;
        let end = self.offset as usize + self.entries.len();
        if self.selection != q.selection
            || self.offset != q.offset
            || self.entries.is_empty()
            || self.entries.len() > PAGE_SIZE
            || end > MAX_ENTRIES
            || self.entries.iter().any(|e| !e.valid())
            || self.next.is_some_and(|next| next as usize != end)
        {
            return Err("invalid manifest page");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub selection: Selection,
    pub index: u32,
    pub offset: u64,
    pub length: u32,
}
impl Read {
    pub fn validate(&self) -> Result<(), &'static str> {
        self.selection.validate()?;
        if self.index as usize >= MAX_ENTRIES
            || self.length == 0
            || self.length as usize > CHUNK_BYTES
            || self.offset.checked_add(self.length as u64).is_none()
        {
            return Err("invalid artifact byte range");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn selection() -> Selection {
        Selection {
            version: VERSION,
            workspace_id: "workspace-example".into(),
            task_id: "task-example".into(),
            artifact_id: "artifact-example".into(),
        }
    }
    #[test]
    fn download_ranges_are_bounded_without_truncating_large_offsets() {
        let mut q = Read {
            selection: selection(),
            index: 0,
            offset: 5 * 1024 * 1024 * 1024,
            length: CHUNK_BYTES as u32,
        };
        assert!(q.validate().is_ok());
        q.offset = u64::MAX;
        assert!(q.validate().is_err());
        q.offset = 0;
        q.length += 1;
        assert!(q.validate().is_err());
        q.length = 0;
        assert!(q.validate().is_err());
    }
    #[test]
    fn manifest_pages_echo_ownership_and_require_forward_progress() {
        let q = Manifest {
            selection: selection(),
            offset: 0,
        };
        let mut page = ManifestPage {
            selection: q.selection.clone(),
            offset: 0,
            entries: vec![Entry {
                path: String::new(),
                directory: true,
                size: 0,
                sha256: String::new(),
                executable: false,
            }],
            next: Some(1),
        };
        assert!(page.validate(&q).is_ok());
        page.next = Some(0);
        assert!(page.validate(&q).is_err());
        page.next = None;
        page.selection.task_id = "foreign-task".into();
        assert!(page.validate(&q).is_err());
        page.selection = q.selection.clone();
        page.entries[0].path = "../escape".into();
        assert!(page.validate(&q).is_err());
    }
}
