//! Read-only session identities; assignment and model-facing IDs remain run scoped.
use super::*;

#[derive(Default)]
pub struct SessionIdentity {
    main_agents: Vec<String>,
    latest_main: Option<String>,
}
impl SessionIdentity {
    /// Runs must be ordered from oldest to newest so the displayed ID stays stable.
    pub fn from_runs(runs: &[Run]) -> Self {
        let mut main_agents = Vec::new();
        let mut latest_main = None;
        for run in runs {
            if let Some(root) = run.agent(&run.root_agent_id)
                && root.role == "main"
                && root.parent_id.is_none()
            {
                latest_main = Some(root.id.clone());
                if !main_agents.contains(&root.id) {
                    main_agents.push(root.id.clone());
                }
            }
        }
        Self {
            main_agents,
            latest_main,
        }
    }
    pub(super) fn read(db: &Connection, workspace: &str, session: &str) -> Result<Self> {
        let mut statement = db.prepare("SELECT document FROM swarm_runs WHERE workspace_id=?1 AND session_id=?2 ORDER BY rowid")?;
        let documents = statement
            .query_map(params![workspace, session], |row| row.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let runs = documents
            .iter()
            .map(|encoded| serde_json::from_str(encoded))
            .collect::<std::result::Result<Vec<Run>, _>>()?;
        Ok(Self::from_runs(&runs))
    }
    pub fn canonical<'a>(&'a self, id: &'a str) -> &'a str {
        if self.is_main(id) {
            &self.main_agents[0]
        } else {
            id
        }
    }
    pub fn is_main(&self, id: &str) -> bool {
        self.main_agents.iter().any(|main| main == id)
    }
    pub fn latest_main(&self) -> Option<&str> {
        self.latest_main.as_deref()
    }
    pub(super) fn aliases<'a>(&'a self, id: &'a str) -> Vec<&'a str> {
        if self.main_agents.iter().any(|main| main == id) {
            self.main_agents.iter().map(String::as_str).collect()
        } else {
            vec![id]
        }
    }
    pub(super) fn main_agents(&self) -> &[String] {
        &self.main_agents
    }
    // Historical pair requests keep their requested identity in the response,
    // preserving exact-pair validation for clients holding an older snapshot.
    pub(super) fn participant(&self, id: &str, pair: Option<&[String; 2]>) -> String {
        if let Some(requested) = pair.and_then(|pair| {
            pair.iter()
                .find(|requested| self.canonical(requested) == self.canonical(id))
        }) {
            requested.clone()
        } else {
            self.canonical(id).to_owned()
        }
    }
}
