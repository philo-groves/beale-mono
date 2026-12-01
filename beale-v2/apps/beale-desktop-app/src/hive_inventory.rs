//! Desktop-local configuration for Hive inventory.
use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) const LOCAL_ONLY: &str = "Local Only";
pub(crate) const LOCAL_HOST: &str = "local";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum MemberId {
    Server { id: String },
    Vm { host: String, id: String },
    Container { id: Uuid },
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Member {
    pub(crate) id: MemberId,
    pub(crate) label: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct WorkspaceScope {
    pub(crate) all_workspaces: bool,
    pub(crate) workspace_ids: Vec<String>,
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

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Cluster {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) used_for: ClusterUsage,
    pub(crate) members: Vec<Member>,
    #[serde(default)]
    pub(crate) workspace_scope: WorkspaceScope,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct ClusterUsage {
    pub(crate) discovery: bool,
    pub(crate) validation: bool,
}

impl Default for ClusterUsage {
    fn default() -> Self {
        Self {
            discovery: true,
            validation: true,
        }
    }
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum ContainerEngine {
    #[default]
    Docker,
    Podman,
}

impl ContainerEngine {
    pub(crate) const ALL: [Self; 2] = [Self::Docker, Self::Podman];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Container {
    pub(crate) id: Uuid,
    pub(crate) name: String,
    pub(crate) engine: ContainerEngine,
    pub(crate) host: String,
    pub(crate) image: String,
    #[serde(default)]
    pub(crate) allow_auto_scaling: bool,
    #[serde(default = "default_max_concurrent_agents")]
    pub(crate) max_concurrent_agents: u32,
}

fn default_max_concurrent_agents() -> u32 {
    1
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Inventory {
    pub(crate) clusters: Vec<Cluster>,
    pub(crate) containers: Vec<Container>,
}

pub(crate) enum Edit {
    SetClusterWorkspaceScope { id: Uuid, scope: WorkspaceScope },
    SaveCluster(Cluster),
    RemoveCluster(Uuid),
    SaveContainer(Container),
    RemoveContainer(Uuid),
}

impl Inventory {
    pub(crate) fn load() -> io::Result<Self> {
        Self::read(&Self::path()?)
    }

    pub(crate) fn commit(edit: Edit) -> io::Result<Self> {
        Self::commit_at(&Self::path()?, edit)
    }

    fn path() -> io::Result<std::path::PathBuf> {
        Ok(beale_host_log::host_root()?.join("desktop-hive-inventory.json"))
    }

    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn apply(&mut self, edit: Edit) -> io::Result<()> {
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

    fn commit_at(path: &Path, edit: Edit) -> io::Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing inventory directory."))?;
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(io::Error::other)?;
        let mut inventory = Self::read(path)?;
        inventory.apply(edit)?;
        let bytes = serde_json::to_vec_pretty(&inventory).map_err(io::Error::other)?;
        let temporary = parent.join(format!("hive-inventory-{}.tmp", Uuid::new_v4()));
        let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map(|()| inventory)
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn validate_name(name: &str) -> io::Result<()> {
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(invalid("Enter a name of up to 80 characters."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_scopes_persist_and_legacy_local_restrictions_are_ignored() {
        let directory = std::env::temp_dir().join(format!("beale-hive-test-{}", Uuid::new_v4()));
        let path = directory.join("inventory.json");
        fs::create_dir(&directory).unwrap();
        fs::write(&path, r#"{"local_workspace_scope":{"all_workspaces":false,"workspace_ids":[]},"clusters":[{"id":"00000000-0000-4000-8000-000000000001","name":"Example Cluster","members":[{"id":{"kind":"server","id":"local"},"label":"Local app server"}]}],"containers":[]}"#).unwrap();
        let saved = Inventory::read(&path).unwrap();
        assert_eq!(saved.clusters[0].workspace_scope, WorkspaceScope::default());
        assert_eq!(saved.clusters[0].used_for, ClusterUsage::default());
        let id = saved.clusters[0].id;
        let restricted = WorkspaceScope {
            all_workspaces: false,
            workspace_ids: vec!["00000000-0000-4000-8000-000000000002".into()],
        };
        Inventory::commit_at(
            &path,
            Edit::SetClusterWorkspaceScope {
                id,
                scope: restricted.clone(),
            },
        )
        .unwrap();
        let saved = Inventory::read(&path).unwrap();
        assert!(
            serde_json::to_value(&saved)
                .unwrap()
                .get("local_workspace_scope")
                .is_none()
        );
        assert_eq!(saved.clusters[0].workspace_scope, restricted);
        for discovery in [false, true] {
            for validation in [false, true] {
                let mut cluster = saved.clusters[0].clone();
                cluster.used_for = ClusterUsage {
                    discovery,
                    validation,
                };
                Inventory::commit_at(&path, Edit::SaveCluster(cluster.clone())).unwrap();
                let reopened = Inventory::read(&path).unwrap();
                assert_eq!(reopened.clusters[0].used_for, cluster.used_for);
                assert_eq!(reopened.clusters[0].workspace_scope, restricted);
            }
        }
        assert!(
            Inventory::commit_at(
                &path,
                Edit::SetClusterWorkspaceScope {
                    id: Uuid::new_v4(),
                    scope: WorkspaceScope::default(),
                }
            )
            .is_err()
        );
        assert!(
            Inventory::commit_at(
                &path,
                Edit::SetClusterWorkspaceScope {
                    id,
                    scope: WorkspaceScope {
                        all_workspaces: true,
                        ..restricted.clone()
                    },
                }
            )
            .is_err()
        );
        assert_eq!(
            Inventory::read(&path).unwrap().clusters[0].workspace_scope,
            restricted
        );
        fs::remove_file(&path).unwrap();
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn existing_containers_default_to_auto_scaling_off() {
        let saved: Inventory = serde_json::from_str(
            r#"{"clusters":[],"containers":[{"id":"00000000-0000-4000-8000-000000000001","name":"Example Container","engine":"Docker","host":"local","image":"example/image"}]}"#,
        )
        .unwrap();
        assert!(!saved.containers[0].allow_auto_scaling);
        assert_eq!(saved.containers[0].max_concurrent_agents, 1);
    }

    #[test]
    fn saves_cluster_members_and_removes_deleted_container_references() {
        let directory = std::env::temp_dir().join(format!("beale-hive-test-{}", Uuid::new_v4()));
        let path = directory.join("inventory.json");
        assert!(Inventory::read(&path).unwrap().clusters.is_empty());
        let container = Container {
            id: Uuid::new_v4(),
            name: "Example Container".to_owned(),
            engine: ContainerEngine::Podman,
            host: LOCAL_HOST.to_owned(),
            image: "registry.example.test/example/image:stable".to_owned(),
            allow_auto_scaling: true,
            max_concurrent_agents: 3,
        };
        Inventory::commit_at(&path, Edit::SaveContainer(container.clone())).unwrap();
        assert!(Inventory::read(&path).unwrap().containers[0].allow_auto_scaling);
        assert_eq!(
            Inventory::read(&path).unwrap().containers[0].max_concurrent_agents,
            3
        );
        let mut second = container.clone();
        second.id = Uuid::new_v4();
        second.max_concurrent_agents = 1;
        Inventory::commit_at(&path, Edit::SaveContainer(second)).unwrap();
        let mut updated = container.clone();
        updated.max_concurrent_agents = 5;
        Inventory::commit_at(&path, Edit::SaveContainer(updated.clone())).unwrap();
        let saved = Inventory::read(&path).unwrap();
        assert_eq!(saved.containers[0].max_concurrent_agents, 5);
        assert_eq!(saved.containers[1].max_concurrent_agents, 1);
        updated.max_concurrent_agents = 0;
        assert!(Inventory::commit_at(&path, Edit::SaveContainer(updated)).is_err());
        let mut cluster = Cluster {
            used_for: ClusterUsage::default(),
            workspace_scope: WorkspaceScope::default(),
            id: Uuid::new_v4(),
            name: "Example Cluster".to_owned(),
            members: vec![
                Member {
                    id: MemberId::Server {
                        id: LOCAL_HOST.to_owned(),
                    },
                    label: "Local app server".to_owned(),
                },
                Member {
                    id: MemberId::Container { id: container.id },
                    label: container.name,
                },
            ],
        };
        Inventory::commit_at(&path, Edit::SaveCluster(cluster.clone())).unwrap();
        assert_eq!(Inventory::read(&path).unwrap().clusters[0].members.len(), 2);
        Inventory::commit_at(&path, Edit::RemoveContainer(container.id)).unwrap();
        cluster.name = "Renamed Example Cluster".to_owned();
        let saved = Inventory::commit_at(&path, Edit::SaveCluster(cluster.clone())).unwrap();
        assert_eq!(saved.clusters.len(), 1);
        assert_eq!(saved.clusters[0].name, cluster.name);
        assert_eq!(saved.clusters[0].members.len(), 1);
        cluster.name = LOCAL_ONLY.to_lowercase();
        assert!(Inventory::commit_at(&path, Edit::SaveCluster(cluster)).is_err());
        assert_eq!(
            Inventory::read(&path).unwrap().clusters[0].name,
            "Renamed Example Cluster"
        );
        fs::remove_file(&path).unwrap();
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
