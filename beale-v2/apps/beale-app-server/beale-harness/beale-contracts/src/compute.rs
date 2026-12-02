//! Shared Hive inventory and compute selection contracts.
use serde::{Deserialize, Serialize};
use std::io;
use uuid::Uuid;

pub const LOCAL_ONLY: &str = "Local Only";
pub const LOCAL_HOST: &str = "local";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemberId {
    Server { id: String },
    Vm { host: String, id: String },
    Container { id: Uuid },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: MemberId,
    pub label: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceScope {
    pub all_workspaces: bool,
    pub workspace_ids: Vec<String>,
}

impl Default for WorkspaceScope {
    fn default() -> Self {
        Self {
            all_workspaces: true,
            workspace_ids: Vec::new(),
        }
    }
}

impl WorkspaceScope {
    fn validate(&self) -> io::Result<()> {
        let unique: std::collections::HashSet<_> = self.workspace_ids.iter().collect();
        if self.workspace_ids.len() > 128
            || unique.len() != self.workspace_ids.len()
            || self.all_workspaces && !self.workspace_ids.is_empty()
            || self
                .workspace_ids
                .iter()
                .any(|id| Uuid::parse_str(id).is_err())
        {
            return Err(invalid("Invalid workspace selection."));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cluster {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub used_for: ClusterUsage,
    pub members: Vec<Member>,
    #[serde(default)]
    pub workspace_scope: WorkspaceScope,
}

impl Cluster {
    pub fn available_for(&self, workspace: &str, purpose: crate::runner::Purpose) -> bool {
        !self.members.is_empty()
            && match purpose {
                crate::runner::Purpose::Discovery => self.used_for.discovery,
                crate::runner::Purpose::Validation => self.used_for.validation,
            }
            && (self.workspace_scope.all_workspaces
                || self
                    .workspace_scope
                    .workspace_ids
                    .iter()
                    .any(|id| id == workspace))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ClusterUsage {
    pub discovery: bool,
    pub validation: bool,
}

impl Default for ClusterUsage {
    fn default() -> Self {
        Self {
            discovery: true,
            validation: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum ContainerEngine {
    #[default]
    Docker,
    Podman,
}

impl ContainerEngine {
    pub const ALL: [Self; 2] = [Self::Docker, Self::Podman];

    pub fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Container {
    pub id: Uuid,
    pub name: String,
    pub engine: ContainerEngine,
    pub host: String,
    pub image: String,
    #[serde(default)]
    pub allow_auto_scaling: bool,
    #[serde(default = "default_max_concurrent_agents")]
    pub max_concurrent_agents: u32,
}

fn default_max_concurrent_agents() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub clusters: Vec<Cluster>,
    pub containers: Vec<Container>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "payload",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Edit {
    SetClusterWorkspaceScope { id: Uuid, scope: WorkspaceScope },
    SaveCluster(Cluster),
    RemoveCluster(Uuid),
    SaveContainer(Container),
    RemoveContainer(Uuid),
}

impl Inventory {
    pub fn validate(&self) -> io::Result<()> {
        if self.clusters.len() > 1024 || self.containers.len() > 1024 {
            return Err(invalid("Inventory is too large."));
        }
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for container in &self.containers {
            if !ids.insert(container.id) || !crate::valid_id(&container.host) {
                return Err(invalid("Invalid container identity."));
            }
            Self::default().apply(Edit::SaveContainer(container.clone()))?;
        }
        ids.clear();
        for cluster in &self.clusters {
            validate_name(&cluster.name)?;
            cluster.workspace_scope.validate()?;
            if !ids.insert(cluster.id)
                || !names.insert(cluster.name.to_lowercase())
                || cluster.name.eq_ignore_ascii_case(LOCAL_ONLY)
                || cluster.members.len() > 1024
            {
                return Err(invalid("Invalid cluster identity."));
            }
            let mut members = std::collections::HashSet::new();
            for member in &cluster.members {
                if !members.insert(serde_json::to_string(&member.id).map_err(io::Error::other)?) {
                    return Err(invalid("Duplicate cluster member."));
                }
                if member.label.is_empty()
                    || member.label.len() > 512
                    || member.label.chars().any(char::is_control)
                {
                    return Err(invalid("Invalid member label."));
                }
                let valid = match &member.id {
                    MemberId::Server { id } => crate::valid_id(id),
                    MemberId::Vm { host, id } => crate::valid_id(host) && crate::valid_id(id),
                    MemberId::Container { id } => self.containers.iter().any(|c| c.id == *id),
                };
                if !valid {
                    return Err(invalid("Invalid cluster member."));
                }
            }
        }
        Ok(())
    }

    pub fn apply(&mut self, edit: Edit) -> io::Result<()> {
        match edit {
            Edit::SetClusterWorkspaceScope { id, scope } => {
                scope.validate()?;
                self.clusters
                    .iter_mut()
                    .find(|cluster| cluster.id == id)
                    .ok_or_else(|| invalid("Cluster is no longer available."))?
                    .workspace_scope = scope;
            }
            Edit::SaveCluster(mut cluster) => {
                validate_name(&cluster.name)?;
                cluster.workspace_scope.validate()?;
                if cluster.name.eq_ignore_ascii_case(LOCAL_ONLY)
                    || self.clusters.iter().any(|item| {
                        item.id != cluster.id && item.name.eq_ignore_ascii_case(&cluster.name)
                    })
                {
                    return Err(invalid("Choose a unique cluster name."));
                }
                cluster.members.retain(|member| match member.id {
                    MemberId::Container { id } => self.containers.iter().any(|item| item.id == id),
                    _ => true,
                });
                if cluster.members.is_empty() {
                    return Err(invalid("Choose at least one member."));
                }
                if let Some(item) = self.clusters.iter_mut().find(|item| item.id == cluster.id) {
                    *item = cluster;
                } else {
                    self.clusters.push(cluster);
                }
            }
            Edit::RemoveCluster(id) => self.clusters.retain(|item| item.id != id),
            Edit::SaveContainer(container) => {
                validate_name(&container.name)?;
                if container.max_concurrent_agents == 0 {
                    return Err(invalid("Max Concurrent Agents must be positive."));
                }
                if container.image.is_empty()
                    || container.image.len() > 512
                    || !container
                        .image
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._:/@-".contains(&c))
                {
                    return Err(invalid(
                        "Enter a container image name with an optional tag or digest.",
                    ));
                }
                if let Some(item) = self
                    .containers
                    .iter_mut()
                    .find(|item| item.id == container.id)
                {
                    *item = container;
                } else {
                    self.containers.push(container);
                }
            }
            Edit::RemoveContainer(id) => {
                self.containers.retain(|item| item.id != id);
                for cluster in &mut self.clusters {
                    cluster
                        .members
                        .retain(|member| member.id != (MemberId::Container { id }));
                }
            }
        }
        Ok(())
    }
}
fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn validate_name(name: &str) -> io::Result<()> {
    if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(invalid("Enter a name of up to 80 characters."));
    }
    Ok(())
}

pub const INVENTORY_PATH: &str = "/v1/hive/inventory";
pub const INVENTORY_EDIT_PATH: &str = "/v1/hive/inventory/edit";
pub const MAX_INVENTORY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub revision: u64,
    pub inventory: Inventory,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mutation {
    pub expected_revision: u64,
    pub edit: Edit,
}

/// None selects Local Only, which is always available for both purposes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub discovery: Option<Uuid>,
    pub validation: Option<Uuid>,
}
impl Selection {
    pub fn for_purpose(cluster_id: Option<Uuid>, purpose: crate::runner::Purpose) -> Self {
        match purpose {
            crate::runner::Purpose::Discovery => Self {
                discovery: cluster_id,
                validation: None,
            },
            crate::runner::Purpose::Validation => Self {
                discovery: None,
                validation: cluster_id,
            },
        }
    }

    pub fn validate(&self, inventory: &Inventory, workspace: &str) -> io::Result<()> {
        for (id, discovery) in [(self.discovery, true), (self.validation, false)] {
            if let Some(id) = id {
                let cluster = inventory
                    .clusters
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or_else(|| invalid("Selected cluster is unavailable."))?;
                if !cluster.available_for(
                    workspace,
                    if discovery {
                        crate::runner::Purpose::Discovery
                    } else {
                        crate::runner::Purpose::Validation
                    },
                ) {
                    return Err(invalid(
                        "Selected cluster is unavailable for this workspace or purpose.",
                    ));
                }
            }
        }
        Ok(())
    }
}
impl TryFrom<crate::v1::ComputeSelection> for Selection {
    type Error = io::Error;
    fn try_from(value: crate::v1::ComputeSelection) -> io::Result<Self> {
        fn id(value: &str) -> io::Result<Option<Uuid>> {
            if value.is_empty() {
                Ok(None)
            } else {
                Uuid::parse_str(value)
                    .map(Some)
                    .map_err(|_| invalid("Invalid compute selection."))
            }
        }
        Ok(Self {
            discovery: id(&value.discovery_cluster_id)?,
            validation: id(&value.validation_cluster_id)?,
        })
    }
}
impl From<Selection> for crate::v1::ComputeSelection {
    fn from(value: Selection) -> Self {
        Self {
            discovery_cluster_id: value.discovery.map(|id| id.to_string()).unwrap_or_default(),
            validation_cluster_id: value
                .validation
                .map(|id| id.to_string())
                .unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selections_require_workspace_and_purpose_but_local_is_always_available() {
        let workspace = Uuid::new_v4().to_string();
        let cluster = Cluster {
            id: Uuid::new_v4(),
            name: "Example cluster".into(),
            used_for: ClusterUsage {
                discovery: false,
                validation: true,
            },
            workspace_scope: WorkspaceScope {
                all_workspaces: false,
                workspace_ids: vec![workspace.clone()],
            },
            members: vec![Member {
                id: MemberId::Server {
                    id: LOCAL_HOST.into(),
                },
                label: "Local app server".into(),
            }],
        };
        let mut inventory = Inventory {
            clusters: vec![cluster.clone()],
            containers: vec![],
        };
        inventory.validate().unwrap();
        Selection::default()
            .validate(&inventory, "another-workspace")
            .unwrap();
        assert!(
            Selection {
                discovery: Some(cluster.id),
                validation: None
            }
            .validate(&inventory, &workspace)
            .is_err()
        );
        let selection = Selection {
            discovery: None,
            validation: Some(cluster.id),
        };
        selection.validate(&inventory, &workspace).unwrap();
        assert!(selection.validate(&inventory, "another-workspace").is_err());
        inventory.clusters.clear();
        assert!(selection.validate(&inventory, &workspace).is_err());
        assert!(
            Selection::try_from(crate::v1::ComputeSelection {
                discovery_cluster_id: "not-an-id".into(),
                validation_cluster_id: String::new()
            })
            .is_err()
        );
    }
}
