use beale_contracts::v1::SessionSummary;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    Findings,
    Surfaces,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
struct Seen {
    findings: u32,
    surfaces: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Checks {
    sessions: HashMap<String, Seen>,
}

impl Checks {
    pub(crate) fn read(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        if bytes.len() > 524_288 {
            return Self::default();
        }
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        std::fs::write(path, bytes)
    }

    pub(crate) fn unread(&self, session: &SessionSummary, kind: Kind) -> u32 {
        let seen = self.sessions.get(&session.id).copied().unwrap_or_default();
        match kind {
            Kind::Findings => session.finding_creations.saturating_sub(seen.findings),
            Kind::Surfaces => session.surface_creations.saturating_sub(seen.surfaces),
        }
    }

    pub(crate) fn mark_workspace(
        &mut self,
        sessions: &[SessionSummary],
        workspace_id: &str,
        kind: Kind,
    ) -> bool {
        let mut changed = false;
        for session in sessions
            .iter()
            .filter(|item| item.workspace_id == workspace_id)
        {
            let total = match kind {
                Kind::Findings => session.finding_creations,
                Kind::Surfaces => session.surface_creations,
            };
            if total == 0 {
                continue;
            }
            let seen = self.sessions.entry(session.id.clone()).or_default();
            let current = match kind {
                Kind::Findings => &mut seen.findings,
                Kind::Surfaces => &mut seen.surfaces,
            };
            if total > *current {
                *current = total;
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_one_view_preserves_the_other_and_new_creations_reappear() {
        let mut checks = Checks::default();
        let mut session = SessionSummary {
            id: "session-example".into(),
            workspace_id: "workspace-example".into(),
            finding_creations: 2,
            surface_creations: 3,
            ..Default::default()
        };
        assert_eq!(checks.unread(&session, Kind::Findings), 2);
        assert!(checks.mark_workspace(&[session.clone()], "workspace-example", Kind::Findings));
        assert_eq!(checks.unread(&session, Kind::Findings), 0);
        assert_eq!(checks.unread(&session, Kind::Surfaces), 3);
        session.finding_creations = 3;
        assert_eq!(checks.unread(&session, Kind::Findings), 1);
        assert!(!checks.mark_workspace(&[session], "other-workspace", Kind::Surfaces));
    }

    #[test]
    fn checked_counts_survive_restart() {
        let path = std::env::temp_dir().join(format!(
            "beale-session-checks-example-{}.json",
            uuid::Uuid::new_v4()
        ));
        let session = SessionSummary {
            id: "session-example".into(),
            workspace_id: "workspace-example".into(),
            surface_creations: 2,
            ..Default::default()
        };
        let mut checks = Checks::default();
        checks.mark_workspace(
            std::slice::from_ref(&session),
            "workspace-example",
            Kind::Surfaces,
        );
        checks.write(&path).unwrap();
        assert_eq!(Checks::read(&path).unread(&session, Kind::Surfaces), 0);
        std::fs::remove_file(path).unwrap();
    }
}
