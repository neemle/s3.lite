use crate::bucket_targets::bucket_targets_functions::targets_from_json;
use serde::{Deserialize, Serialize};
use crate::bucket_targets::BucketTarget;

/// BucketTargets represents a slice of bucket targets by type and endpoint
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketTargets {
    // stored as "targets"; "Targets" is accepted too (an earlier build wrote it, and reading only that spelling dropped
    // every remote target stored in the other one)
    #[serde(rename = "targets", alias = "Targets", deserialize_with = "targets_from_json")]
    pub targets: Vec<BucketTarget>,
}

impl BucketTargets {
/// Empty returns true if struct is empty.
    pub fn empty(&self) -> bool {
        self.targets.iter().all(BucketTarget::empty)
    }
}
