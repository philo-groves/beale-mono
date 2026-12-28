//! Bounded read-only context exchange for tool reviewers.
use serde::{Deserialize, Serialize};

pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_PAGE_BYTES: u32 = 16_384;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileRead {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "page_size")]
    pub limit: u32,
}
fn page_size() -> u32 {
    8192
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inspection {
    pub id: String,
    pub path: String,
}
impl Inspection {
    pub fn valid(&self) -> bool {
        crate::runner::valid_id(&self.id)
            && !self.path.is_empty()
            && self.path.len() <= 4096
            && !self.path.contains('\0')
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InspectionReply {
    pub id: String,
    /// Full bounded source; only the host-redacted page reaches a reviewer.
    pub source: Option<String>,
}
impl InspectionReply {
    pub fn valid(&self) -> bool {
        crate::runner::valid_id(&self.id)
            && self
                .source
                .as_ref()
                .is_none_or(|text| text.len() <= MAX_SOURCE_BYTES && !text.contains('\0'))
    }
}
