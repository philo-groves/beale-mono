//! OAI 948 phase and durable coverage boundaries. No host storage details.
use serde::{Deserialize, Serialize};
pub const PATH: &str = "/v1/sessions/coverage";
pub const TOOL: &str = "swarm_coverage";
pub const VERSION: u32 = 1;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    FindAuditTargets,
}
impl Phase {
    pub fn key(self) -> &'static str {
        "find_audit_targets"
    }
    pub fn label(self) -> &'static str {
        "Find Audit Targets"
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    AuditTarget,
    NotSelected,
    Limited,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub surface_id: String,
    pub reviewed_revision: u64,
    pub outcome: Outcome,
    pub rationale: String,
    pub evidence: Vec<String>,
    pub limitations: String,
    pub unprivileged_reachability: String,
}
impl Report {
    pub fn valid(&self) -> bool {
        crate::valid_id(&self.surface_id)
            && self.reviewed_revision > 0
            && !self.rationale.trim().is_empty()
            && self.rationale.len() <= 4096
            && !self.unprivileged_reachability.trim().is_empty()
            && self.unprivileged_reachability.len() <= 2048
            && self.limitations.len() <= 4096
            && self.evidence.len() <= 16
            && self
                .evidence
                .iter()
                .all(|e| !e.trim().is_empty() && e.len() <= 1024)
            && if self.outcome == Outcome::Limited {
                !self.limitations.trim().is_empty()
            } else {
                !self.evidence.is_empty()
            }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Status {
        #[serde(default)]
        after: u64,
    },
    Claim {},
    Report {
        report: Report,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub session_id: String,
    #[serde(default)]
    pub after: u64,
    #[serde(default)]
    pub retry_failed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub number: u64,
    pub surface_id: String,
    pub observed_revision: u64,
    pub state: String,
    pub attempts: u32,
    pub agent_id: String,
    pub report: Option<Report>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Page {
    pub version: u32,
    pub phase: Phase,
    pub total: u64,
    pub pending: u64,
    pub assigned: u64,
    pub audit_targets: u64,
    pub not_selected: u64,
    pub limited: u64,
    pub failed: u64,
    pub items: Vec<Item>,
    pub next_after: u64,
}
impl Page {
    pub fn remaining(&self) -> u64 {
        self.pending + self.assigned
    }
}
pub fn definition() -> serde_json::Value {
    serde_json::json!({"type":"function","name":TOOL,"description":"OAI 948 durable coverage. status pages the session's frozen surfaces. claim atomically leases up to 8 pending surfaces to this agent (replay returns its unfinished batch). report records an evidence-backed triage outcome for one leased surface. This classification never changes scope approval. Finish every assigned item before claiming more. Use limited with concrete limitations when exploration is impossible; do not infer a vulnerability from precedent alone.","parameters":{"type":"object","properties":{"action":{"type":"string","enum":["status","claim","report"]},"after":{"type":"integer","minimum":0},"report":{"type":"object","properties":{"surface_id":{"type":"string"},"reviewed_revision":{"type":"integer","minimum":1},"outcome":{"type":"string","enum":["audit_target","not_selected","limited"]},"rationale":{"type":"string"},"evidence":{"type":"array","items":{"type":"string"}},"limitations":{"type":"string"},"unprivileged_reachability":{"type":"string"}},"required":["surface_id","reviewed_revision","outcome","rationale","evidence","limitations","unprivileged_reachability"],"additionalProperties":false}},"required":["action"],"additionalProperties":false}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{Inventory, Selection, SwarmConfiguration};
    #[test]
    fn phase_is_single_immutable_selection_and_rejects_unknown_values() {
        let selected = Selection::try_from(crate::v1::ComputeSelection {
            swarm_configuration: "oai_948".into(),
            ..Default::default()
        })
        .unwrap();
        assert!(selected.is_swarm());
        assert_eq!(selected.phase, Some(Phase::FindAuditTargets));
        selected
            .validate(&Inventory::default(), "workspace-example")
            .unwrap();
        let wire: crate::v1::ComputeSelection = selected.clone().into();
        assert_eq!(wire.phase, "find_audit_targets");
        assert_eq!(Selection::try_from(wire).unwrap(), selected);
        for (swarm, phase) in [
            ("subagents", "find_audit_targets"),
            ("oai_948", "next_phase"),
            ("none", "find_audit_targets"),
        ] {
            assert!(
                Selection::try_from(crate::v1::ComputeSelection {
                    swarm_configuration: swarm.into(),
                    phase: phase.into(),
                    ..Default::default()
                })
                .is_err()
            );
        }
        assert!(
            Selection {
                swarm_configuration: Some(SwarmConfiguration::Oai948),
                ..Default::default()
            }
            .validate(&Inventory::default(), "workspace-example")
            .is_err()
        );
    }
    #[test]
    fn evidence_or_explicit_limitation_is_required_and_commands_are_typed() {
        let mut report = Report {
            surface_id: "S1".into(),
            reviewed_revision: 1,
            outcome: Outcome::AuditTarget,
            rationale: "Example parser reaches a privileged boundary".into(),
            evidence: vec![],
            limitations: String::new(),
            unprivileged_reachability: "Unknown".into(),
        };
        assert!(!report.valid());
        report.evidence.push("tool-example".into());
        assert!(report.valid());
        report.evidence.clear();
        report.outcome = Outcome::Limited;
        report.limitations = "Fixture not accessible".into();
        assert!(report.valid());
        assert!(
            serde_json::from_value::<Command>(
                serde_json::json!({"action":"claim","agent_id":"other"})
            )
            .is_err()
        );
        assert!(
            !crate::questions::Answer::Delegated {
                text: "Example guidance".into()
            }
            .valid(&crate::questions::Draft {
                question: "Example?".into(),
                options: vec!["One".into(), "Two".into()]
            })
        );
    }
}
