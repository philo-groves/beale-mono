//! Workspace identity shared by clients, persistence, and the research harness.

use serde::{Deserialize, Serialize};

/// Zero deliberately means Security for messages and manifests predating modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, prost::Enumeration)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum WorkspaceMode {
    Security = 0,
    Mathematics = 1,
    History = 2,
    Puzzles = 3,
    Investigations = 4,
    Ciphers = 5,
}

impl WorkspaceMode {
    pub const fn map_type_hint(self) -> &'static str {
        match self {
            Self::Security => "For example code.module or api.endpoint.",
            Self::Mathematics => {
                "math.definition, math.object, math.assumption, math.lemma, math.literature, math.question"
            }
            Self::History => {
                "history.source, history.edition, history.person, history.place, history.event, history.question"
            }
            Self::Puzzles => {
                "puzzle.given, puzzle.variable, puzzle.rule, puzzle.constraint, puzzle.state, puzzle.question"
            }
            Self::Investigations => {
                "investigation.source, investigation.entity, investigation.event, investigation.document, investigation.question"
            }
            Self::Ciphers => {
                "cipher.ciphertext, cipher.transcription, cipher.alphabet, cipher.corpus, cipher.transformation, cipher.question"
            }
        }
    }
    pub const fn map_label(self) -> &'static str {
        if matches!(self, Self::Security) {
            "Surfaces"
        } else {
            "Research Map"
        }
    }
    pub const fn map_types(self) -> &'static [&'static str] {
        match self {
            Self::Security => &[
                "repository",
                "code.module",
                "code.package",
                "code.file",
                "documentation",
                "binary",
                "service",
                "api.endpoint",
                "domain",
                "host",
                "container",
                "configuration",
                "other",
            ],
            Self::Mathematics => &[
                "math.definition",
                "math.object",
                "math.assumption",
                "math.lemma",
                "math.literature",
                "math.question",
            ],
            Self::History => &[
                "history.source",
                "history.edition",
                "history.person",
                "history.place",
                "history.event",
                "history.question",
            ],
            Self::Puzzles => &[
                "puzzle.given",
                "puzzle.variable",
                "puzzle.rule",
                "puzzle.constraint",
                "puzzle.state",
                "puzzle.question",
            ],
            Self::Investigations => &[
                "investigation.source",
                "investigation.entity",
                "investigation.event",
                "investigation.document",
                "investigation.question",
            ],
            Self::Ciphers => &[
                "cipher.ciphertext",
                "cipher.transcription",
                "cipher.alphabet",
                "cipher.corpus",
                "cipher.transformation",
                "cipher.question",
            ],
        }
    }
    pub const fn map_item_label(self) -> &'static str {
        match self {
            Self::Security => "Surface",
            _ => "Entity",
        }
    }
    pub const fn map_items_label(self) -> &'static str {
        match self {
            Self::Security => "surfaces",
            _ => "entities",
        }
    }
    pub const fn map_add_label(self) -> &'static str {
        match self {
            Self::Security => "Add Surface",
            _ => "Add Entity",
        }
    }
    pub const fn map_edit_label(self) -> &'static str {
        match self {
            Self::Security => "Edit Surface",
            _ => "Edit Entity",
        }
    }
    pub const fn map_remove_label(self) -> &'static str {
        match self {
            Self::Security => "Remove Surface",
            _ => "Remove Entity",
        }
    }
    pub const fn map_relations(self) -> &'static [&'static str] {
        match self {
            Self::Security => &["contains", "calls", "depends_on", "exposes"],
            Self::Mathematics => &["depends_on", "assumes", "implies", "contradicts"],
            Self::History => &[
                "precedes",
                "cites",
                "derived_from",
                "corroborates",
                "contradicts",
            ],
            Self::Puzzles => &["constrains", "depends_on", "transitions_to", "contradicts"],
            Self::Investigations => &[
                "precedes",
                "supports",
                "contradicts",
                "derived_from",
                "associated_with",
            ],
            Self::Ciphers => &[
                "transcribed_from",
                "transforms_to",
                "uses_alphabet",
                "tested_against",
            ],
        }
    }
    pub fn accepts_map_type(self, type_id: &str) -> bool {
        Self::Security.map_types().contains(&type_id)
            || self.map_types().contains(&type_id)
            || type_id.starts_with("custom.")
            || (self == Self::Security && type_id.starts_with("kit."))
            || (self != Self::Security && ["documentation", "other"].contains(&type_id))
    }
    pub const fn question_label(self) -> &'static str {
        match self {
            Self::Security => "Threat scenarios",
            Self::Mathematics => "Proof strategies and counterexamples",
            Self::History => "Competing interpretations",
            Self::Puzzles => "Solution strategies",
            Self::Investigations => "Competing hypotheses",
            Self::Ciphers => "Cipher and transcription hypotheses",
        }
    }
    pub const fn findings_view(self) -> &'static str {
        match self {
            Self::Security => "Impact and reachability",
            Self::Mathematics => "Proof dependencies",
            Self::History => "Sources and chronology",
            Self::Puzzles => "Constraint checks",
            Self::Investigations => "Timeline and hypotheses",
            Self::Ciphers => "Candidate decodings",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Security,
        Self::Mathematics,
        Self::History,
        Self::Puzzles,
        Self::Investigations,
        Self::Ciphers,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Security => "Security Mode",
            Self::Mathematics => "Mathematics Mode",
            Self::History => "History Mode",
            Self::Puzzles => "Puzzles Mode",
            Self::Investigations => "Investigations Mode",
            Self::Ciphers => "Ciphers Mode",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1::{CreateWorkspaceRequest, WorkspaceImportRequest, WorkspaceSummary};
    use prost::Message;

    #[test]
    fn legacy_messages_default_to_security_and_all_modes_round_trip() {
        assert_eq!(CreateWorkspaceRequest::decode(&[][..]).unwrap().mode, 0);
        assert_eq!(WorkspaceSummary::decode(&[][..]).unwrap().mode, 0);
        assert_eq!(WorkspaceImportRequest::decode(&[][..]).unwrap().mode, 0);
        for mode in WorkspaceMode::ALL {
            let request = CreateWorkspaceRequest {
                mode: mode as i32,
                ..Default::default()
            };
            let decoded =
                CreateWorkspaceRequest::decode(request.encode_to_vec().as_slice()).unwrap();
            assert_eq!(WorkspaceMode::try_from(decoded.mode).unwrap(), mode);
            let summary = WorkspaceSummary {
                mode: mode as i32,
                ..Default::default()
            };
            assert_eq!(
                WorkspaceSummary::decode(summary.encode_to_vec().as_slice())
                    .unwrap()
                    .mode,
                mode as i32
            );
            let import = WorkspaceImportRequest {
                mode: mode as i32,
                ..Default::default()
            };
            assert_eq!(
                WorkspaceImportRequest::decode(import.encode_to_vec().as_slice())
                    .unwrap()
                    .mode,
                mode as i32
            );
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<WorkspaceMode>(&json).unwrap(), mode);
        }
        assert!(WorkspaceMode::try_from(100).is_err());
        assert!(serde_json::from_str::<WorkspaceMode>("\"unknown\"").is_err());
    }
}
