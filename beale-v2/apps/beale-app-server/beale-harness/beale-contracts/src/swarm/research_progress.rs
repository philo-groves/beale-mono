//! Canonical finding progress, separate from report and agent counts.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchProgress {
    pub candidates_created: u64,
    pub findings_updated: u64,
    pub completed_assignments: u64,
    /// Ask for concrete dispositions; this is not a finding quota.
    pub disposition_check_required: bool,
}
