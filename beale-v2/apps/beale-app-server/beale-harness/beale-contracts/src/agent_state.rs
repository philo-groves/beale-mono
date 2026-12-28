//! Canonical serializable agent-loop checkpoint state, shared by hosts and guest runners.
use crate::inference::{InferenceCall, MessageFormat};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 1;

/// The recorded result of a call identity within one execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompletedCall {
    pub name: String,
    pub arguments: String,
    pub output: String,
}

/// A provider tool call awaiting execution, with stable identities for the
/// host's review and outcome records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingCall {
    pub call: InferenceCall,
    pub review_id: String,
    pub publish_id: String,
}

impl PendingCall {
    pub fn new(call: InferenceCall) -> Self {
        Self {
            call,
            review_id: Uuid::new_v4().to_string(),
            publish_id: Uuid::new_v4().to_string(),
        }
    }
}

/// Why a turn ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    /// The model gave its answer.
    #[default]
    Answer,
    Stopped,
    Safeguard,
    Yielded,
    ReviewUnavailable,
    /// The provider or its tool calls failed after tools ran.
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub enum Phase {
    Infer {
        operation_id: String,
    },
    Tools {
        calls: Vec<PendingCall>,
        /// Batched Anthropic results not yet sent in this round.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        batch: Vec<Value>,
        /// Conversation length before this round's provider output. Context
        /// compaction keeps everything after it exact.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prior_input_len: Option<usize>,
    },
    Done {
        operation_id: String,
        answer: String,
        #[serde(default)]
        ending: Ending,
    },
}

/// The durable state of one turn. A host can serialize it after any
/// transition and continue later from exactly that point.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoopState {
    pub format: MessageFormat,
    pub input: Vec<Value>,
    pub provider_failures: u32,
    /// Context reassessments after an explicit provider safeguard, per turn.
    #[serde(default)]
    pub safeguard_recoveries: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_usage: Option<crate::inference::ContextUsage>,
    #[serde(default)]
    pub context_compactions: u32,
    pub executed_calls: u32,
    pub replayed_calls: u32,
    pub completed: BTreeMap<String, CompletedCall>,
    pub phase: Phase,
}

impl LoopState {
    pub fn new(format: MessageFormat, input: Vec<Value>) -> Self {
        Self {
            format,
            input,
            provider_failures: 0,
            safeguard_recoveries: 0,
            context_usage: None,
            context_compactions: 0,
            executed_calls: 0,
            replayed_calls: 0,
            completed: BTreeMap::new(),
            phase: Phase::Infer {
                operation_id: Uuid::new_v4().to_string(),
            },
        }
    }

    pub fn finish(&mut self, ending: Ending, answer: String) {
        self.phase = Phase::Done {
            operation_id: Uuid::new_v4().to_string(),
            answer,
            ending,
        };
    }
}
