//! Vocabulary the data-usage cache is built from: the histogram intervals, the per-object scanner summary and the
//! replication config the scanner caches per bucket.
#![warn(unused_must_use)]
use crate::reloc::usage_cache::admin_types;
use crate::reloc::usage_cache::part_01_data_usage_hash::TierStats;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::units;
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

#[derive(Clone, Debug, Default)]
pub struct ObjectHistogramInterval {
    pub name: &'static str,
    pub start: i64,
    pub end: i64,
}

// dataUsageBucketLenV1 must be length of ObjectsHistogramIntervalsV1
pub const DATA_USAGE_BUCKET_LEN_V1: usize = 7;
// dataUsageBucketLen must be length of ObjectsHistogramIntervals
pub const DATA_USAGE_BUCKET_LEN: usize = 11;
pub const DATA_USAGE_VERSION_LEN: usize = 7;

// ObjectsHistogramIntervalsV1 is the list of all intervals
// of object sizes to be included in objects histogram(V1).
pub const OBJECTS_HISTOGRAM_INTERVALS_V1: [ObjectHistogramInterval; DATA_USAGE_BUCKET_LEN_V1] = [
    ObjectHistogramInterval { name: "LESS_THAN_1024_B", start: 0, end: units::KIB - 1 },
    ObjectHistogramInterval { name: "BETWEEN_1024B_AND_1_MB", start: units::KIB, end: units::MIB - 1 },
    ObjectHistogramInterval { name: "BETWEEN_1_MB_AND_10_MB", start: units::MIB, end: units::MIB * 10 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_10_MB_AND_64_MB", start: units::MIB * 10, end: units::MIB * 64 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_64_MB_AND_128_MB", start: units::MIB * 64, end: units::MIB * 128 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_128_MB_AND_512_MB", start: units::MIB * 128, end: units::MIB * 512 - 1 },
    ObjectHistogramInterval { name: "GREATER_THAN_512_MB", start: units::MIB * 512, end: i64::MAX },
];

// ObjectsHistogramIntervals is the list of all intervals
// of object sizes to be included in objects histogram.
// Note: this histogram expands 1024B-1MB to incl. 1024B-64KB, 64KB-256KB, 256KB-512KB and 512KB-1MiB
pub const OBJECTS_HISTOGRAM_INTERVALS: [ObjectHistogramInterval; DATA_USAGE_BUCKET_LEN] = [
    ObjectHistogramInterval { name: "LESS_THAN_1024_B", start: 0, end: units::KIB - 1 },
    ObjectHistogramInterval { name: "BETWEEN_1024_B_AND_64_KB", start: units::KIB, end: 64 * units::KIB - 1 }, // not exported, for support use only
    ObjectHistogramInterval { name: "BETWEEN_64_KB_AND_256_KB", start: 64 * units::KIB, end: 256 * units::KIB - 1 }, // not exported, for support use only
    ObjectHistogramInterval { name: "BETWEEN_256_KB_AND_512_KB", start: 256 * units::KIB, end: 512 * units::KIB - 1 }, // not exported, for support use only
    ObjectHistogramInterval { name: "BETWEEN_512_KB_AND_1_MB", start: 512 * units::KIB, end: units::MIB - 1 }, // not exported, for support use only
    ObjectHistogramInterval { name: "BETWEEN_1024B_AND_1_MB", start: units::KIB, end: units::MIB - 1 },
    ObjectHistogramInterval { name: "BETWEEN_1_MB_AND_10_MB", start: units::MIB, end: units::MIB * 10 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_10_MB_AND_64_MB", start: units::MIB * 10, end: units::MIB * 64 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_64_MB_AND_128_MB", start: units::MIB * 64, end: units::MIB * 128 - 1 },
    ObjectHistogramInterval { name: "BETWEEN_128_MB_AND_512_MB", start: units::MIB * 128, end: units::MIB * 512 - 1 },
    ObjectHistogramInterval { name: "GREATER_THAN_512_MB", start: units::MIB * 512, end: i64::MAX },
];

// ObjectsVersionCountIntervals is the list of all intervals
// of object version count to be included in objects histogram.
pub const OBJECTS_VERSION_COUNT_INTERVALS: [ObjectHistogramInterval; DATA_USAGE_VERSION_LEN] = [
    ObjectHistogramInterval { name: "UNVERSIONED", start: 0, end: 0 },
    ObjectHistogramInterval { name: "SINGLE_VERSION", start: 1, end: 1 },
    ObjectHistogramInterval { name: "BETWEEN_2_AND_10", start: 2, end: 9 },
    ObjectHistogramInterval { name: "BETWEEN_10_AND_100", start: 10, end: 99 },
    ObjectHistogramInterval { name: "BETWEEN_100_AND_1000", start: 100, end: 999 },
    ObjectHistogramInterval { name: "BETWEEN_1000_AND_10000", start: 1000, end: 9999 },
    ObjectHistogramInterval { name: "GREATER_THAN_10000", start: 10000, end: i64::MAX },
];

#[derive(Debug, Clone, Default)]
pub struct SizeSummary {
    pub total_size: i64,
    pub versions: u64,
    pub delete_markers: u64,
    pub replicated_size: i64,
    pub replicated_count: i64,
    pub pending_size: i64,
    pub failed_size: i64,
    pub replica_size: i64,
    pub replica_count: i64,
    pub pending_count: u64,
    pub failed_count: u64,
    pub repl_target_stats: HashMap<String, ReplTargetSizeSummary>,
    pub tiers: HashMap<String, TierStats>,
}

// replTargetSizeSummary holds summary of replication stats by target
#[derive(Debug, Clone, Default)]
pub struct ReplTargetSizeSummary {
    pub replicated_size: i64,
    pub replicated_count: i64,
    pub pending_size: i64,
    pub failed_size: i64,
    pub pending_count: u64,
    pub failed_count: u64,
}

pub const DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS: usize = 250_000; // Compact when this many subfolders in a single folder (even top level).

#[derive(Debug, Clone, Default)]
pub struct ReplicationConfig {
    pub config: Option<replication::Config>,
    pub remotes: Option<admin_types::BucketTargets>,
}

pub const DATA_USAGE_ROOT: &str = s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;

impl ReplicationConfig {
    pub fn empty(&self) -> bool {
        self.config.is_none()
    }

    pub fn replicate(&self, options: &replication::ObjectOpts) -> bool {
        self.config.as_ref().unwrap().replicate(options)
    }
}
