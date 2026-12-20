//! Shared Hive inventory and compute selection contracts.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use uuid::Uuid;

pub const LOCAL_ONLY: &str = "Local Only";
pub const LOCAL_HOST: &str = "local";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MemberId {
    /// App server selected for inference, not agent-loop placement.
    Server {
        id: String,
    },
    Vm {
        host: String,
        id: String,
    },
    Container {
        id: Uuid,
    },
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
    pub members: Vec<Member>,
    #[serde(default)]
    pub workspace_scope: WorkspaceScope,
}

impl Cluster {
    pub fn available_for(&self, workspace: &str) -> bool {
        !self.members.is_empty()
            && (self.workspace_scope.all_workspaces
                || self
                    .workspace_scope
                    .workspace_ids
                    .iter()
                    .any(|id| id == workspace))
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
    /// Legacy multi-host definitions remain readable; new edits use one owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    pub image: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dockerfile: Option<String>,
    #[serde(default)]
    pub allow_auto_scaling: bool,
    #[serde(default = "default_max_concurrent_agents")]
    pub max_concurrent_agents: u32,
}

impl Container {
    pub fn host_ids(&self) -> Vec<&str> {
        if self.hosts.is_empty() {
            vec![&self.host]
        } else {
            self.hosts.iter().map(String::as_str).collect()
        }
    }
}

pub const MAX_DOCKERFILE_BYTES: usize = 32 * 1024;

pub fn dockerfile_image(id: Uuid, source: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
    format!("beale-local-{id}:{}", &digest[..32])
}

pub fn validate_dockerfile(source: &str) -> io::Result<()> {
    if source.trim().is_empty()
        || source.len() > MAX_DOCKERFILE_BYTES
        || source.contains('\0')
        || !source.lines().any(|line| {
            line.split_ascii_whitespace()
                .next()
                .is_some_and(|instruction| instruction.eq_ignore_ascii_case("FROM"))
        })
    {
        return Err(invalid(
            "Enter a Dockerfile of up to 32 KiB with a FROM instruction.",
        ));
    }
    Ok(())
}

fn default_max_concurrent_agents() -> u32 {
    1
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    pub clusters: Vec<Cluster>,
    pub containers: Vec<Container>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
                if !crate::valid_id(&container.host)
                    || container.hosts.len() > 32
                    || (!container.hosts.is_empty()
                        && (!container.hosts.contains(&container.host)
                            || container.hosts.iter().any(|host| !crate::valid_id(host))
                            || container
                                .hosts
                                .iter()
                                .collect::<std::collections::HashSet<_>>()
                                .len()
                                != container.hosts.len()))
                {
                    return Err(invalid("Choose one or more unique Hive app servers."));
                }
                if let Some(source) = &container.dockerfile {
                    validate_dockerfile(source)?;
                    if container.image != dockerfile_image(container.id, source) {
                        return Err(invalid(
                            "Dockerfile image reference does not match its source.",
                        ));
                    }
                }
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
/// A container-only edit admitted from an enabled Hive peer.
pub const PEER_CONTAINER_SYNC_PATH: &str = "/v1/hive/containers/sync";
/// Lists definitions owned by this app server for a paired Hive peer.
pub const PEER_CONTAINER_LIST_PATH: &str = "/v1/hive/containers";
pub const DOCKERFILE_VALIDATE_PATH: &str = "/v1/hive/containers/dockerfile/validate";
pub const PEER_DOCKERFILE_VALIDATE_PATH: &str = "/v1/hive/containers/dockerfile/validate-peer";
pub const DOCKERFILE_DRAFT_PATH: &str = "/v1/hive/containers/dockerfile/draft";
pub const DOCKERFILE_DRAFT_STREAM_PATH: &str = "/v1/hive/containers/dockerfile/draft/stream";
pub const DOCKERFILE_REPAIR_PATH: &str = "/v1/hive/containers/dockerfile/repair";
pub const DOCKERFILE_DRAFT_STREAM_CONTENT_TYPE: &str = "application/x-ndjson";
pub const MAX_DOCKERFILE_DRAFT_EVENT_BYTES: usize = MAX_DOCKERFILE_BYTES * 6 + 8 * 1024;
pub const MAX_DOCKERFILE_INSTRUCTIONS_BYTES: usize = 8 * 1024;
pub const MAX_DOCKERFILE_DIAGNOSTIC_BYTES: usize = 512;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerfileDraftRequest {
    pub instructions: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerfileDraftResponse {
    pub dockerfile: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerfileRepairRequest {
    pub instructions: String,
    pub dockerfile: String,
    pub diagnostic: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerfileRepairResponse {
    pub dockerfile: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DockerfileValidationResponse {
    pub valid: bool,
    pub message: String,
    #[serde(default)]
    pub diagnostic: String,
    #[serde(default)]
    pub repairable: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DockerfileDraftEvent {
    Progress {
        text: String,
    },
    ReasoningDelta {
        text: String,
        output_index: u64,
        summary_index: u64,
    },
    DraftDelta {
        text: String,
    },
    Completed {
        dockerfile: String,
    },
    Failed {
        message: String,
    },
}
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwarmConfiguration {
    None,
    Subagents,
    Oai948,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    #[serde(default)]
    pub agent: Option<Uuid>,
    #[serde(default)]
    pub lead: Option<Uuid>,
    pub discovery: Option<Uuid>,
    pub validation: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_configuration: Option<SwarmConfiguration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<crate::coverage::Phase>,
}
impl Selection {
    pub fn is_swarm(&self) -> bool {
        matches!(
            self.swarm_configuration,
            Some(SwarmConfiguration::Subagents | SwarmConfiguration::Oai948)
        )
    }
    pub fn is_oai948(&self) -> bool {
        self.swarm_configuration == Some(SwarmConfiguration::Oai948)
    }
    pub fn for_purpose(cluster_id: Option<Uuid>, purpose: crate::runner::Purpose) -> Self {
        match purpose {
            crate::runner::Purpose::Discovery => Self {
                discovery: cluster_id,
                ..Self::default()
            },
            crate::runner::Purpose::Validation => Self {
                validation: cluster_id,
                ..Self::default()
            },
        }
    }

    pub fn validate(&self, inventory: &Inventory, workspace: &str) -> io::Result<()> {
        if self.is_oai948() != self.phase.is_some() {
            return Err(invalid(
                "OAI 948 requires exactly one phase; other swarms cannot select a phase.",
            ));
        }
        match self.swarm_configuration {
            Some(SwarmConfiguration::None)
                if self.lead.is_some() || self.discovery.is_some() || self.validation.is_some() =>
            {
                return Err(invalid("Standalone sessions cannot select Swarm compute."));
            }
            Some(SwarmConfiguration::Subagents | SwarmConfiguration::Oai948)
                if self.agent.is_some() =>
            {
                return Err(invalid("Subagents sessions cannot select Agent Compute."));
            }
            None if self.agent.is_some() || self.lead.is_some() => {
                return Err(invalid("Legacy sessions cannot select agent compute."));
            }
            _ => {}
        }
        for id in [self.agent, self.lead, self.discovery, self.validation]
            .into_iter()
            .flatten()
        {
            let cluster = inventory
                .clusters
                .iter()
                .find(|c| c.id == id)
                .ok_or_else(|| invalid("Selected cluster is unavailable."))?;
            if !cluster.available_for(workspace) {
                return Err(invalid(
                    "Selected cluster is unavailable for this workspace.",
                ));
            }
            if !cluster
                .members
                .iter()
                .any(|member| matches!(member.id, MemberId::Vm { .. } | MemberId::Container { .. }))
            {
                return Err(invalid(
                    "Selected cluster needs a virtual machine or container for agent execution.",
                ));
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
            phase: match value.phase.as_str() {
                "" if value.swarm_configuration == "oai_948" => {
                    Some(crate::coverage::Phase::FindAuditTargets)
                }
                "" => None,
                "find_audit_targets" if value.swarm_configuration == "oai_948" => {
                    Some(crate::coverage::Phase::FindAuditTargets)
                }
                _ => return Err(invalid("Invalid phase for Swarm configuration.")),
            },
            agent: id(&value.agent_cluster_id)?,
            lead: id(&value.lead_cluster_id)?,
            discovery: id(&value.discovery_cluster_id)?,
            validation: id(&value.validation_cluster_id)?,
            swarm_configuration: match value.swarm_configuration.as_str() {
                "" => None,
                "none" => Some(SwarmConfiguration::None),
                "subagents" => Some(SwarmConfiguration::Subagents),
                "oai_948" => Some(SwarmConfiguration::Oai948),
                _ => return Err(invalid("Invalid Swarm configuration.")),
            },
        })
    }
}
impl From<Selection> for crate::v1::ComputeSelection {
    fn from(value: Selection) -> Self {
        Self {
            phase: value
                .phase
                .map(|phase| phase.key().to_owned())
                .unwrap_or_default(),
            agent_cluster_id: value.agent.map(|id| id.to_string()).unwrap_or_default(),
            lead_cluster_id: value.lead.map(|id| id.to_string()).unwrap_or_default(),
            discovery_cluster_id: value.discovery.map(|id| id.to_string()).unwrap_or_default(),
            validation_cluster_id: value
                .validation
                .map(|id| id.to_string())
                .unwrap_or_default(),
            swarm_configuration: match value.swarm_configuration {
                None => String::new(),
                Some(SwarmConfiguration::None) => "none".into(),
                Some(SwarmConfiguration::Subagents) => "subagents".into(),
                Some(SwarmConfiguration::Oai948) => "oai_948".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dockerfile_draft_stream_events_round_trip_with_explicit_kinds() {
        use super::DockerfileDraftEvent;
        let events = [
            DockerfileDraftEvent::Progress {
                text: "Preparing example draft".into(),
            },
            DockerfileDraftEvent::ReasoningDelta {
                text: "Selecting example packages".into(),
                output_index: 2,
                summary_index: 3,
            },
            DockerfileDraftEvent::DraftDelta {
                text: "FROM example.test/base:1".into(),
            },
            DockerfileDraftEvent::Completed {
                dockerfile: "FROM example.test/base:1".into(),
            },
            DockerfileDraftEvent::Failed {
                message: "Example failure".into(),
            },
        ];
        for event in events {
            let encoded = serde_json::to_vec(&event).unwrap();
            assert_eq!(
                serde_json::from_slice::<DockerfileDraftEvent>(&encoded).unwrap(),
                event
            );
        }
        assert!(
            serde_json::from_str::<DockerfileDraftEvent>(r#"{"kind":"unknown","text":"example"}"#)
                .is_err()
        );
    }

    use super::*;
    #[test]
    fn old_cluster_usage_is_ignored_when_loading_inventory() {
        let id = Uuid::new_v4();
        let old = serde_json::json!({
            "id": id,
            "name": "Example cluster",
            "used_for": {"discovery": false, "validation": false},
            "members": [{
                "id": {"kind": "server", "id": LOCAL_HOST},
                "label": "Local app server"
            }]
        });
        let cluster: Cluster = serde_json::from_value(old).unwrap();
        assert!(cluster.available_for("workspace-example"));
        assert!(
            serde_json::to_value(cluster)
                .unwrap()
                .get("used_for")
                .is_none()
        );
    }

    #[test]
    fn dockerfile_source_is_bound_to_its_local_image_and_old_records_remain_valid() {
        let id = Uuid::new_v4();
        let source = "FROM example.test/research:1\nRUN echo example";
        let mut container = Container {
            id,
            name: "Example container".into(),
            engine: ContainerEngine::Docker,
            host: LOCAL_HOST.into(),
            hosts: Vec::new(),
            image: dockerfile_image(id, source),
            dockerfile: Some(source.into()),
            allow_auto_scaling: false,
            max_concurrent_agents: 1,
        };
        let mut inventory = Inventory::default();
        inventory
            .apply(Edit::SaveContainer(container.clone()))
            .unwrap();
        container.image = "example:wrong".into();
        assert!(
            Inventory::default()
                .apply(Edit::SaveContainer(container))
                .is_err()
        );
        assert!(validate_dockerfile("# FROM example:1\nRUN echo example").is_err());
        assert!(
            validate_dockerfile("FROM\texample:1\nCOPY --from=0 /bin/example /bin/example").is_ok()
        );
        let old: Container = serde_json::from_value(serde_json::json!({
            "id": id, "name": "Example old container", "engine": "Docker",
            "host": LOCAL_HOST, "image": "example:stable", "max_concurrent_agents": 1
        }))
        .unwrap();
        assert!(old.dockerfile.is_none());
        inventory.apply(Edit::SaveContainer(old)).unwrap();
    }

    #[test]
    fn multi_host_container_preserves_legacy_records_and_rejects_duplicate_hosts() {
        let mut container = Container {
            id: Uuid::new_v4(),
            name: "Example shared container".into(),
            engine: ContainerEngine::Docker,
            host: LOCAL_HOST.into(),
            hosts: vec![LOCAL_HOST.into(), "server-example".into()],
            image: "example.test/research:1".into(),
            dockerfile: None,
            allow_auto_scaling: true,
            max_concurrent_agents: 2,
        };
        let mut inventory = Inventory::default();
        inventory
            .apply(Edit::SaveContainer(container.clone()))
            .unwrap();
        assert_eq!(
            inventory.containers[0].host_ids(),
            [LOCAL_HOST, "server-example"]
        );
        container.hosts.push("server-example".into());
        assert!(inventory.apply(Edit::SaveContainer(container)).is_err());
        let mut legacy = serde_json::to_value(&inventory.containers[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("hosts");
        let legacy: Container = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.host_ids(), [LOCAL_HOST]);
    }
    #[test]
    fn selections_require_workspace_but_local_is_always_available() {
        let workspace = Uuid::new_v4().to_string();
        let cluster = Cluster {
            id: Uuid::new_v4(),
            name: "Example cluster".into(),
            workspace_scope: WorkspaceScope {
                all_workspaces: false,
                workspace_ids: vec![workspace.clone()],
            },
            members: vec![
                Member {
                    id: MemberId::Server {
                        id: LOCAL_HOST.into(),
                    },
                    label: "Local app server".into(),
                },
                Member {
                    id: MemberId::Vm {
                        host: LOCAL_HOST.into(),
                        id: "vm-example".into(),
                    },
                    label: "Example VM".into(),
                },
            ],
        };
        let mut inventory = Inventory {
            clusters: vec![cluster.clone()],
            containers: vec![],
        };
        inventory.validate().unwrap();
        Selection::default()
            .validate(&inventory, "another-workspace")
            .unwrap();
        Selection {
            discovery: Some(cluster.id),
            ..Default::default()
        }
        .validate(&inventory, &workspace)
        .unwrap();
        let selection = Selection {
            validation: Some(cluster.id),
            ..Default::default()
        };
        selection.validate(&inventory, &workspace).unwrap();
        assert!(selection.validate(&inventory, "another-workspace").is_err());
        inventory.clusters.clear();
        assert!(selection.validate(&inventory, &workspace).is_err());
        assert!(
            Selection::try_from(crate::v1::ComputeSelection {
                discovery_cluster_id: "not-an-id".into(),
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn session_compute_modes_validate_and_round_trip() {
        use prost::Message;
        let workspace = "workspace-example";
        let id = Uuid::new_v4();
        let inventory = Inventory {
            clusters: vec![Cluster {
                id,
                name: "Example compute".into(),
                members: vec![
                    Member {
                        id: MemberId::Server {
                            id: LOCAL_HOST.into(),
                        },
                        label: "Example server".into(),
                    },
                    Member {
                        id: MemberId::Vm {
                            host: LOCAL_HOST.into(),
                            id: "vm-example".into(),
                        },
                        label: "Example VM".into(),
                    },
                ],
                workspace_scope: WorkspaceScope {
                    all_workspaces: false,
                    workspace_ids: vec![workspace.into()],
                },
            }],
            containers: Vec::new(),
        };
        let standalone = Selection {
            agent: Some(id),
            swarm_configuration: Some(SwarmConfiguration::None),
            ..Default::default()
        };
        standalone.validate(&inventory, workspace).unwrap();
        assert!(standalone.validate(&inventory, "other-workspace").is_err());
        let wire: crate::v1::ComputeSelection = standalone.clone().into();
        let decoded = crate::v1::ComputeSelection::decode(wire.encode_to_vec().as_slice()).unwrap();
        assert_eq!(Selection::try_from(decoded).unwrap(), standalone);
        assert!(
            Selection {
                lead: Some(id),
                ..standalone.clone()
            }
            .validate(&inventory, workspace)
            .is_err()
        );
        let swarm = Selection {
            lead: Some(id),
            swarm_configuration: Some(SwarmConfiguration::Subagents),
            ..Default::default()
        };
        swarm.validate(&inventory, workspace).unwrap();
        assert!(
            Selection {
                agent: Some(id),
                ..swarm.clone()
            }
            .validate(&inventory, workspace)
            .is_err()
        );
        assert_eq!(
            Selection::try_from(crate::v1::ComputeSelection {
                swarm_configuration: "unknown".into(),
                ..Default::default()
            })
            .err()
            .map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
        let old: Selection =
            serde_json::from_str(r#"{"discovery":null,"validation":null}"#).unwrap();
        assert_eq!(old, Selection::default());
    }

    #[test]
    fn inference_server_alone_is_not_agent_compute() {
        let id = Uuid::new_v4();
        let inventory = Inventory {
            clusters: vec![Cluster {
                id,
                name: "Inference only".into(),
                members: vec![Member {
                    id: MemberId::Server {
                        id: LOCAL_HOST.into(),
                    },
                    label: "Local app server".into(),
                }],
                workspace_scope: WorkspaceScope::default(),
            }],
            containers: Vec::new(),
        };
        assert!(
            Selection {
                agent: Some(id),
                swarm_configuration: Some(SwarmConfiguration::None),
                ..Default::default()
            }
            .validate(&inventory, "workspace-example")
            .is_err()
        );
    }
}
