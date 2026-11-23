use std::time::Duration as StdDuration;
use crate::logger::{
    LOG_KIND_ALL, LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL,
    LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION,
    LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING,
    LogKind, LogMask,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use crate::misc::TargetIDStatus;
use s3lite_time::Timestamp;
use crate::info::sysroot::sys_path;
use std::io;
use std::path::Path;

// ---------------------------------------------------------------------------
// Backend / storage info
// ---------------------------------------------------------------------------

/// BackendDisks - represents the map of endpoint-disks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendDisks(pub HashMap<String, i32>);

impl std::ops::Deref for BackendDisks {
    type Target = HashMap<String, i32>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for BackendDisks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl BackendDisks {
/// Merge - Reduce two endpoint-disk maps into a single one (values of equal keys are summed).
    pub fn merge(&self, d2: &BackendDisks) -> BackendDisks {
        let mut merged: HashMap<String, i32> = HashMap::new();
        for (k, value) in self.0.iter() {
            merged.insert(k.clone(), *value);
        }
        for (k, value) in d2.0.iter() {
            *merged.entry(k.clone()).or_insert(0) += *value;
        }
        BackendDisks(merged)
    }

/// Sum - Return the sum of the disks in the endpoint-disk map.
    pub fn sum(&self) -> i32 {
        let mut total_disks = 0;
        for (_, value) in self.0.iter() {
            total_disks += *value;
        }
        total_disks
    }
}
