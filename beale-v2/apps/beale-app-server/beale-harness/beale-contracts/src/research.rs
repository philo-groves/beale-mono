//! Domain-specific Findings contracts. Security retains its existing lifecycle.
use crate::{findings::EvidenceRef, workspace_mode::WorkspaceMode};
use serde::{Deserialize, Serialize};
pub const PATH: &str = "/v1/research-findings";
pub const TOOLS: &[&str] = &[
    "research_findings_query",
    "research_findings_read",
    "research_findings_create",
    "research_findings_update",
    "research_findings_assess",
    "research_findings_history",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub reference: String,
    pub passage: String,
    pub provenance: String,
    pub independence_group: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub when: String,
    pub description: String,
    pub source: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Details {
    Mathematics {
        statement: String,
        assumptions: Vec<String>,
        proof: String,
        proof_obligations: Vec<String>,
        counterexample: String,
    },
    History {
        claim: String,
        period: String,
        sources: Vec<Source>,
        interpretation: String,
        alternatives: Vec<String>,
        contradictions: Vec<String>,
    },
    Puzzles {
        rules: Vec<String>,
        solution: String,
        steps: Vec<String>,
        validity: String,
        uniqueness: String,
        optimality: String,
        search_completeness: String,
    },
    Investigations {
        claim: String,
        timeline: Vec<Event>,
        hypotheses: Vec<String>,
        corroboration: String,
        contradictions: Vec<String>,
        conclusion: String,
    },
    Ciphers {
        ciphertext: String,
        transcription: String,
        plaintext: String,
        key: String,
        transformations: Vec<String>,
        verification: String,
        unresolved_symbols: Vec<String>,
        alternatives: Vec<String>,
    },
}
impl Details {
    pub fn mode(&self) -> WorkspaceMode {
        match self {
            Self::Mathematics { .. } => WorkspaceMode::Mathematics,
            Self::History { .. } => WorkspaceMode::History,
            Self::Puzzles { .. } => WorkspaceMode::Puzzles,
            Self::Investigations { .. } => WorkspaceMode::Investigations,
            Self::Ciphers { .. } => WorkspaceMode::Ciphers,
        }
    }
    pub fn draft(mode: WorkspaceMode) -> Option<Self> {
        Some(match mode {
            WorkspaceMode::Security => return None,
            WorkspaceMode::Mathematics => Self::Mathematics {
                statement: String::new(),
                assumptions: vec![],
                proof: String::new(),
                proof_obligations: vec![],
                counterexample: String::new(),
            },
            WorkspaceMode::History => Self::History {
                claim: String::new(),
                period: String::new(),
                sources: vec![],
                interpretation: String::new(),
                alternatives: vec![],
                contradictions: vec![],
            },
            WorkspaceMode::Puzzles => Self::Puzzles {
                rules: vec![],
                solution: String::new(),
                steps: vec![],
                validity: String::new(),
                uniqueness: String::new(),
                optimality: String::new(),
                search_completeness: String::new(),
            },
            WorkspaceMode::Investigations => Self::Investigations {
                claim: String::new(),
                timeline: vec![],
                hypotheses: vec![],
                corroboration: String::new(),
                contradictions: vec![],
                conclusion: String::new(),
            },
            WorkspaceMode::Ciphers => Self::Ciphers {
                ciphertext: String::new(),
                transcription: String::new(),
                plaintext: String::new(),
                key: String::new(),
                transformations: vec![],
                verification: String::new(),
                unresolved_symbols: vec![],
                alternatives: vec![],
            },
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    ReviewedProof,
    Counterexample,
    Sourced,
    Corroborated,
    Disputed,
    ValidSolution,
    Inconclusive,
    Supported,
    Refuted,
    ReproducibleDecode,
}
impl Outcome {
    pub fn for_mode(mode: WorkspaceMode) -> &'static [Self] {
        use Outcome::*;
        match mode {
            WorkspaceMode::Security => &[],
            WorkspaceMode::Mathematics => &[ReviewedProof, Counterexample, Inconclusive],
            WorkspaceMode::History => &[Sourced, Corroborated, Disputed, Inconclusive],
            WorkspaceMode::Puzzles => &[ValidSolution, Refuted, Inconclusive],
            WorkspaceMode::Investigations => &[Supported, Disputed, Refuted, Inconclusive],
            WorkspaceMode::Ciphers => &[ReproducibleDecode, Refuted, Inconclusive],
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::ReviewedProof => "Reviewed proof",
            Self::Counterexample => "Counterexample",
            Self::Sourced => "Sourced",
            Self::Corroborated => "Corroborated",
            Self::Disputed => "Disputed",
            Self::ValidSolution => "Valid solution",
            Self::Inconclusive => "Inconclusive",
            Self::Supported => "Supported",
            Self::Refuted => "Refuted",
            Self::ReproducibleDecode => "Reproducible decode",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub revision: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assessment {
    pub outcome: Outcome,
    pub rationale: String,
    pub evidence_refs: Vec<EvidenceRef>,
    pub evidence_digests: Vec<crate::findings::EvidenceDigest>,
    pub limitations: Vec<String>,
    pub at_ms: u64,
    pub current: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub summary: String,
    pub question: String,
    pub entity_ids: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub details: Details,
    pub assessment: Option<Assessment>,
    pub revision: u64,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}
impl Record {
    pub fn status_label(&self) -> &'static str {
        match &self.assessment {
            Some(a) if a.current => a.outcome.label(),
            Some(_) => "Needs review",
            None => "Draft",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Query {
        #[serde(default)]
        offset: u32,
        #[serde(default)]
        text: String,
    },
    Read {
        id: String,
    },
    Create {
        title: String,
        summary: String,
        question: String,
    },
    Update {
        id: String,
        expected_revision: u64,
        title: String,
        summary: String,
        question: String,
        entity_ids: Vec<String>,
        dependencies: Vec<Dependency>,
        details: Box<Details>,
        reason: String,
    },
    Assess {
        id: String,
        expected_revision: u64,
        outcome: Outcome,
        rationale: String,
        evidence_refs: Vec<EvidenceRef>,
        limitations: Vec<String>,
    },
    History {
        id: String,
        #[serde(default)]
        offset: u32,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub workspace_id: String,
    pub command: Command,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Page {
        records: Vec<Record>,
        next_offset: Option<u32>,
    },
    Record {
        record: Box<Record>,
    },
    History {
        revisions: Vec<crate::findings::Revision>,
        next_offset: Option<u32>,
    },
}
