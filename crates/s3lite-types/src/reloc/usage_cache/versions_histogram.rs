use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};
use crate::reloc::usage_cache::constants::{DATA_USAGE_VERSION_LEN, OBJECTS_VERSION_COUNT_INTERVALS};

// versionsHistogram is a histogram of number of versions in an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "versionsHistogram")]
pub struct VersionsHistogram(pub [u64; DATA_USAGE_VERSION_LEN]);

impl Default for VersionsHistogram {
    fn default() -> Self {
        VersionsHistogram([0u64; DATA_USAGE_VERSION_LEN])
    }
}

impl VersionsHistogram {
// add a version count to the histogram.
    pub fn add(&mut self, versions: u64) {
        let versions_histogram = self;
        // The intervals follow each other from zero: the first one that ends at or after the count holds it.
        if let Some(index) = OBJECTS_VERSION_COUNT_INTERVALS.iter().position(|interval| versions <= interval.end as u64) {
            versions_histogram.0[index] += 1;
        }
    }

// toMap returns the map to a map[string]uint64.
    pub fn to_map(&self) -> HashMap<String, u64> {
        let versions_histogram = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(DATA_USAGE_VERSION_LEN);
        for (i, count) in versions_histogram.0.iter().copied().enumerate() {
            res.insert(OBJECTS_VERSION_COUNT_INTERVALS[i].name.to_string(), count);
        }
        res
    }
}
