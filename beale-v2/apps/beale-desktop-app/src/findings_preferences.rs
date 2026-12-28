//! Device-local findings visibility, keyed by workspace identity.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{collections::BTreeMap, io::Read, path::Path};
use uuid::Uuid;

const MAX_BYTES: usize = 262_144;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Severity {
    #[default]
    All,
    Critical,
    High,
    Medium,
    Low,
    Unscored,
}

impl Severity {
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::Critical,
        Self::High,
        Self::Medium,
        Self::Low,
        Self::Unscored,
    ];
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Unscored => "unscored",
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Critical => "Critical",
            Self::High => "High",
            Self::Medium => "Medium",
            Self::Low => "Low",
            Self::Unscored => "Unscored",
        }
    }
    pub(crate) fn matches(self, record: &beale_contracts::findings::Summary) -> bool {
        use beale_contracts::findings::Rating;
        match self {
            Self::All => true,
            Self::Critical => record.rating() == Some(Rating::Critical),
            Self::High => record.rating() == Some(Rating::High),
            Self::Medium => record.rating() == Some(Rating::Medium),
            Self::Low => record.rating() == Some(Rating::Low),
            Self::Unscored => record.rating().is_none(),
        }
    }

    fn bit(self) -> u8 {
        match self {
            Self::All => 0,
            Self::Critical => 1,
            Self::High => 2,
            Self::Medium => 4,
            Self::Low => 8,
            Self::Unscored => 16,
        }
    }
}

/// No specific severities selected means All. Selecting All clears the custom
/// selection; clearing its last member also restores All.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SeveritySelection(u8);

impl SeveritySelection {
    pub(crate) fn selected(self, severity: Severity) -> bool {
        match severity {
            Severity::All => self.0 == 0,
            _ => self.0 & severity.bit() != 0,
        }
    }

    pub(crate) fn toggle(&mut self, severity: Severity) {
        if severity == Severity::All {
            self.0 = 0;
        } else {
            self.0 ^= severity.bit();
        }
    }

    pub(crate) fn matches(self, record: &beale_contracts::findings::Summary) -> bool {
        self.selected(Severity::All)
            || Severity::ALL
                .into_iter()
                .any(|severity| self.selected(severity) && severity.matches(record))
    }
}

impl From<Severity> for SeveritySelection {
    fn from(severity: Severity) -> Self {
        Self(severity.bit())
    }
}

impl Serialize for SeveritySelection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Severity::ALL
            .into_iter()
            .filter(|severity| *severity != Severity::All && self.selected(*severity))
            .collect::<Vec<_>>()
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SeveritySelection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Single(Severity),
            Multiple(Vec<Severity>),
        }
        let values = match Saved::deserialize(deserializer)? {
            Saved::Single(severity) => vec![severity],
            Saved::Multiple(values) => values,
        };
        if values.contains(&Severity::All) {
            return Ok(Self::default());
        }
        Ok(Self(
            values
                .into_iter()
                .fold(0, |bits, severity| bits | severity.bit()),
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Visibility {
    pub(crate) show_rejected: bool,
    pub(crate) show_reported: bool,
    pub(crate) severity: SeveritySelection,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            show_rejected: false,
            show_reported: true,
            severity: SeveritySelection::default(),
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    workspaces: BTreeMap<Uuid, Visibility>,
}

impl Preferences {
    pub(crate) fn get(&self, workspace: Uuid) -> Visibility {
        self.workspaces.get(&workspace).copied().unwrap_or_default()
    }

    pub(crate) fn set(&mut self, workspace: Uuid, visibility: Visibility) {
        if visibility == Visibility::default() {
            self.workspaces.remove(&workspace);
        } else {
            self.workspaces.insert(workspace, visibility);
        }
    }

    pub(crate) fn read(path: &Path) -> Self {
        let Ok(file) = std::fs::File::open(path) else {
            return Self::default();
        };
        let mut bytes = Vec::new();
        if file
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() > MAX_BYTES
        {
            return Self::default();
        }
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        if bytes.len() > MAX_BYTES {
            return Err(std::io::Error::other(
                "Findings preferences exceed the storage limit",
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_visibility_survives_reloading_and_defaults_remain_independent() {
        let root = std::env::temp_dir().join(format!(
            "beale-findings-preferences-example-{}",
            Uuid::new_v4()
        ));
        let path = root.join("visibility.json");
        let first = Uuid::from_u128(1);
        let second = Uuid::from_u128(2);
        let mut selected = SeveritySelection::from(Severity::Critical);
        selected.toggle(Severity::High);
        let mut preferences = Preferences::read(&path);
        preferences.set(
            first,
            Visibility {
                show_rejected: true,
                show_reported: false,
                severity: selected,
            },
        );
        preferences.write(&path).unwrap();
        let mut restored = Preferences::read(&path);
        assert_eq!(
            restored.get(first),
            Visibility {
                show_rejected: true,
                show_reported: false,
                severity: selected,
            }
        );
        assert_eq!(restored.get(second), Visibility::default());
        restored.set(
            second,
            Visibility {
                show_rejected: true,
                show_reported: true,
                ..Visibility::default()
            },
        );
        restored.write(&path).unwrap();
        let restored = Preferences::read(&path);
        assert!(!restored.get(first).show_reported);
        assert_eq!(restored.get(first).severity, selected);
        assert!(restored.get(second).show_reported);
        std::fs::write(&path, b"{truncated").unwrap();
        assert_eq!(Preferences::read(&path).get(first), Visibility::default());
        let legacy: Visibility = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy, Visibility::default());
        let previous: Visibility =
            serde_json::from_str(r#"{"show_rejected":true,"show_reported":false}"#).unwrap();
        assert_eq!(previous.severity, SeveritySelection::default());
        let single: Visibility = serde_json::from_str(r#"{"severity":"high"}"#).unwrap();
        assert!(single.severity.selected(Severity::High));
        assert!(!single.severity.selected(Severity::Critical));
        let mut selected = restored.get(first).severity;
        selected.toggle(Severity::Critical);
        assert!(selected.selected(Severity::High));
        assert!(!selected.selected(Severity::Critical));
        selected.toggle(Severity::High);
        assert!(selected.selected(Severity::All));
        selected.toggle(Severity::Low);
        selected.toggle(Severity::All);
        assert_eq!(selected, SeveritySelection::default());
        std::fs::remove_dir_all(root).unwrap();
    }
}
