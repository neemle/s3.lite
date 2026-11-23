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
use crate::reloc::usage_cache::constants::{DATA_USAGE_BUCKET_LEN, OBJECTS_HISTOGRAM_INTERVALS, OBJECTS_HISTOGRAM_INTERVALS_V1};
use crate::reloc::usage_cache::size_histogram_v1::SizeHistogramV1;

// sizeHistogram is a size histogram.
// TODO(port): serde only supports arrays up to 32 elements; check dataUsageBucketLen
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "sizeHistogram")]
pub struct SizeHistogram(pub [u64; DATA_USAGE_BUCKET_LEN]);

impl Default for SizeHistogram {
    fn default() -> Self {
        SizeHistogram([0u64; DATA_USAGE_BUCKET_LEN])
    }
}

impl SizeHistogram {
// add a size to the histogram.
    pub fn add(&mut self, size: i64) {
        let size_histogram = self;
        // Fetch the histogram interval corresponding
        // to the passed object size.
        for (i, interval) in OBJECTS_HISTOGRAM_INTERVALS.iter().enumerate() {
            if size >= interval.start && size <= interval.end {
                size_histogram.0[i] += 1;
                break;
            }
        }
    }

// mergeV1 is used to migrate data usage cache from sizeHistogramV1 to
    // sizeHistogram
    pub(crate) fn merge_v1(&mut self, legacy: &SizeHistogramV1) {
        let size_histogram = self;
        let (mut oidx, mut nidx): (usize, usize) = (0, 0);
        while oidx < legacy.0.len() {
            let (int_old, int_new) = (&OBJECTS_HISTOGRAM_INTERVALS_V1[oidx], &OBJECTS_HISTOGRAM_INTERVALS[nidx]);
            // skip intervals that aren't common to both histograms
            if int_old.start != int_new.start || int_old.end != int_new.end {
                nidx += 1;
                continue;
            }
            size_histogram.0[nidx] += legacy.0[oidx];
            oidx += 1;
            nidx += 1;
        }
    }

// toMap returns the map to a map[string]uint64.
    pub fn to_map(&self) -> HashMap<String, u64> {
        let size_histogram = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(DATA_USAGE_BUCKET_LEN);
        let mut spl_count: u64 = 0;
        for (i, count) in size_histogram.0.iter().copied().enumerate() {
            let sz_int = &OBJECTS_HISTOGRAM_INTERVALS[i];
            if units::KIB as i64 == sz_int.start && sz_int.end == units::MIB as i64 - 1 {
                // spl interval: [1024B, 1MiB)
                res.insert(sz_int.name.to_string(), spl_count);
            } else if units::KIB as i64 <= sz_int.start && sz_int.end <= units::MIB as i64 - 1 {
                // intervals that fall within the spl interval above; they
                // appear earlier in this array of intervals, see
                // ObjectsHistogramIntervals
                spl_count += count;
                // fallthrough
                res.insert(sz_int.name.to_string(), count);
            } else {
                res.insert(sz_int.name.to_string(), count);
            }
        }
        res
    }
}
