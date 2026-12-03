//! Feature-neutral research identities. A reference never enables its owner.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    ToolCall,
    Artifact,
    Surface,
    Document,
    Url,
    Other,
    SessionTurn,
    Finding,
    ThreatScenario,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceRef {
    pub kind: EvidenceKind,
    #[serde(alias = "ref")]
    pub reference: String,
    #[serde(default)]
    pub note: Option<String>,
}

impl EvidenceRef {
    pub fn valid(&self) -> bool {
        !self.reference.trim().is_empty()
            && self.reference.len() <= 2048
            && !self.reference.contains('\0')
            && self
                .note
                .as_ref()
                .is_none_or(|n| n.len() <= 1000 && !n.contains('\0'))
    }
}

/// Legacy surface kinds are retained by their wire adapter. Unknown kinds
/// remain external citations and never acquire internal-object authority.
impl From<&crate::v1::SurfaceEvidence> for EvidenceRef {
    fn from(value: &crate::v1::SurfaceEvidence) -> Self {
        Self {
            kind: serde_json::from_value(serde_json::Value::String(value.kind.clone()))
                .unwrap_or(EvidenceKind::Other),
            reference: value.reference.clone(),
            note: (!value.note.is_empty()).then(|| value.note.clone()),
        }
    }
}

/// A workspace-local object reference. Threat scenarios use `S1/T1`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectRef {
    pub kind: EvidenceKind,
    pub reference: String,
    #[serde(default)]
    pub revision: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Resolution {
    Available {
        revision: u64,
        sha256: String,
    },
    /// The owning feature is absent, disabled, or not scoped to this workspace.
    Unavailable,
    Missing,
    Retired,
    /// An external citation, not a host-accepted object.
    External,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceBinding {
    pub object: ObjectRef,
    pub resolution: Resolution,
}

/// Copied into assessments and verification records. Editing a surface's
/// current snapshot cannot rewrite those historical copies. Values are
/// recorded observations, not a host assertion that a target was inspected.
#[derive(Clone, PartialEq, Eq, ::prost::Message, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetSnapshot {
    #[prost(string, tag = "1")]
    pub kind: String,
    #[prost(string, tag = "2")]
    pub locator: String,
    #[prost(string, tag = "3")]
    pub version: String,
    #[prost(string, tag = "4")]
    pub environment: String,
    #[prost(uint64, tag = "5")]
    pub observed_at_ms: u64,
}

impl TargetSnapshot {
    pub fn valid(&self) -> bool {
        let text = |value: &str, max: usize| {
            !value.trim().is_empty() && value.len() <= max && !value.contains('\0')
        };
        text(&self.locator, 2048)
            && text(&self.version, 256)
            && self.environment.len() <= 4000
            && !self.environment.contains('\0')
            && self.observed_at_ms > 0
            && self.observed_at_ms <= i64::MAX as u64
            && match self.kind.as_str() {
                "repository_commit" => {
                    matches!(self.version.len(), 40 | 64)
                        && self.version.bytes().all(|b| b.is_ascii_hexdigit())
                }
                "binary_sha256" => crate::plugins::digest(&self.version),
                "deployment" | "document_version" => true,
                _ => false,
            }
    }
}

pub fn snapshot_schema() -> serde_json::Value {
    serde_json::json!({"type":"array","maxItems":16,"items":{"type":"object","properties":{
        "kind":{"type":"string","enum":["repository_commit","binary_sha256","deployment","document_version"]},
        "locator":{"type":"string"},"version":{"type":"string"},"environment":{"type":"string"},
        "observed_at_ms":{"type":"integer","minimum":1}},
        "required":["kind","locator","version","environment","observed_at_ms"],"additionalProperties":false}})
}

pub fn object_schema() -> serde_json::Value {
    serde_json::json!({"type":"array","maxItems":32,"items":{"type":"object","properties":{
        "kind":{"type":"string","enum":["surface","finding","threat_scenario","artifact","document"]},
        "reference":{"type":"string"},"revision":{"type":["integer","null"],"minimum":1}},
        "required":["kind","reference"],"additionalProperties":false}})
}

impl ObjectRef {
    pub fn valid(&self) -> bool {
        !self.reference.trim().is_empty()
            && self.reference.len() <= 512
            && !self.reference.contains('\0')
            && self.revision.is_none_or(|v| v > 0 && v <= i64::MAX as u64)
            && match self.kind {
                EvidenceKind::Surface => numbered_id(&self.reference, 'S'),
                EvidenceKind::Finding => numbered_id(&self.reference, 'F'),
                EvidenceKind::ThreatScenario => self
                    .reference
                    .split_once('/')
                    .is_some_and(|(s, t)| numbered_id(s, 'S') && numbered_id(t, 'T')),
                _ => true,
            }
    }
}

pub fn numbered_id(value: &str, prefix: char) -> bool {
    value.strip_prefix(prefix).is_some_and(|v| {
        !v.starts_with('0')
            && !v.is_empty()
            && v.bytes().all(|b| b.is_ascii_digit())
            && v.parse::<u64>().is_ok_and(|n| n > 0)
    })
}
