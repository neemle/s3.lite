use crate::prelude::*;
use crate::bucket_replication_utils::resync_target::ResyncTarget;

// The inherent impls of ObjectToDelete and DeletedObject moved with the types (s3lite-types reloc::usage).

/// ResyncTargetsInfo holds a slice of targets with resync info per target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTargetsInfo {
    #[serde(rename = "target", default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<ResyncTarget>,
}
