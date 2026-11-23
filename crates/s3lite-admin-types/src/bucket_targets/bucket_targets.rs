use crate::bucket_targets::bucket_targets_functions::targets_from_json;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};
use crate::bucket_targets::bucket_target::BucketTarget;

/// BucketTargets represents a slice of bucket targets by type and endpoint
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BucketTargets {
    // madmin-go: `json:"targets"` (the port used "Targets", which dropped every remote target stored by Go)
    #[serde(rename = "targets", alias = "Targets", deserialize_with = "targets_from_json")]
    pub targets: Vec<BucketTarget>,
}

impl BucketTargets {
/// Empty returns true if struct is empty.
    pub fn empty(&self) -> bool {
        self.targets.iter().all(BucketTarget::empty)
    }
}
