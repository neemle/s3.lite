//! Vocabulary the data-usage cache is built from: the histogram intervals, the per-object scanner summary and the
//! replication config the scanner caches per bucket.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;

#[derive(Clone, Debug, Default)]
pub struct objectHistogramInterval {
    pub name: &'static str,
    pub start: i64,
    pub end: i64,
}

// dataUsageBucketLenV1 must be length of ObjectsHistogramIntervalsV1
pub const dataUsageBucketLenV1: usize = 7;
// dataUsageBucketLen must be length of ObjectsHistogramIntervals
pub const dataUsageBucketLen: usize = 11;
pub const dataUsageVersionLen: usize = 7;

// ObjectsHistogramIntervalsV1 is the list of all intervals
// of object sizes to be included in objects histogram(V1).
pub const ObjectsHistogramIntervalsV1: [objectHistogramInterval; dataUsageBucketLenV1] = [
    objectHistogramInterval { name: "LESS_THAN_1024_B", start: 0, end: units::KIB - 1 },
    objectHistogramInterval { name: "BETWEEN_1024B_AND_1_MB", start: units::KIB, end: units::MIB - 1 },
    objectHistogramInterval { name: "BETWEEN_1_MB_AND_10_MB", start: units::MIB, end: units::MIB * 10 - 1 },
    objectHistogramInterval { name: "BETWEEN_10_MB_AND_64_MB", start: units::MIB * 10, end: units::MIB * 64 - 1 },
    objectHistogramInterval { name: "BETWEEN_64_MB_AND_128_MB", start: units::MIB * 64, end: units::MIB * 128 - 1 },
    objectHistogramInterval { name: "BETWEEN_128_MB_AND_512_MB", start: units::MIB * 128, end: units::MIB * 512 - 1 },
    objectHistogramInterval { name: "GREATER_THAN_512_MB", start: units::MIB * 512, end: i64::MAX },
];

// ObjectsHistogramIntervals is the list of all intervals
// of object sizes to be included in objects histogram.
// Note: this histogram expands 1024B-1MB to incl. 1024B-64KB, 64KB-256KB, 256KB-512KB and 512KB-1MiB
pub const ObjectsHistogramIntervals: [objectHistogramInterval; dataUsageBucketLen] = [
    objectHistogramInterval { name: "LESS_THAN_1024_B", start: 0, end: units::KIB - 1 },
    objectHistogramInterval { name: "BETWEEN_1024_B_AND_64_KB", start: units::KIB, end: 64 * units::KIB - 1 }, // not exported, for support use only
    objectHistogramInterval { name: "BETWEEN_64_KB_AND_256_KB", start: 64 * units::KIB, end: 256 * units::KIB - 1 }, // not exported, for support use only
    objectHistogramInterval { name: "BETWEEN_256_KB_AND_512_KB", start: 256 * units::KIB, end: 512 * units::KIB - 1 }, // not exported, for support use only
    objectHistogramInterval { name: "BETWEEN_512_KB_AND_1_MB", start: 512 * units::KIB, end: units::MIB - 1 }, // not exported, for support use only
    objectHistogramInterval { name: "BETWEEN_1024B_AND_1_MB", start: units::KIB, end: units::MIB - 1 },
    objectHistogramInterval { name: "BETWEEN_1_MB_AND_10_MB", start: units::MIB, end: units::MIB * 10 - 1 },
    objectHistogramInterval { name: "BETWEEN_10_MB_AND_64_MB", start: units::MIB * 10, end: units::MIB * 64 - 1 },
    objectHistogramInterval { name: "BETWEEN_64_MB_AND_128_MB", start: units::MIB * 64, end: units::MIB * 128 - 1 },
    objectHistogramInterval { name: "BETWEEN_128_MB_AND_512_MB", start: units::MIB * 128, end: units::MIB * 512 - 1 },
    objectHistogramInterval { name: "GREATER_THAN_512_MB", start: units::MIB * 512, end: i64::MAX },
];

// ObjectsVersionCountIntervals is the list of all intervals
// of object version count to be included in objects histogram.
pub const ObjectsVersionCountIntervals: [objectHistogramInterval; dataUsageVersionLen] = [
    objectHistogramInterval { name: "UNVERSIONED", start: 0, end: 0 },
    objectHistogramInterval { name: "SINGLE_VERSION", start: 1, end: 1 },
    objectHistogramInterval { name: "BETWEEN_2_AND_10", start: 2, end: 9 },
    objectHistogramInterval { name: "BETWEEN_10_AND_100", start: 10, end: 99 },
    objectHistogramInterval { name: "BETWEEN_100_AND_1000", start: 100, end: 999 },
    objectHistogramInterval { name: "BETWEEN_1000_AND_10000", start: 1000, end: 9999 },
    objectHistogramInterval { name: "GREATER_THAN_10000", start: 10000, end: i64::MAX },
];

#[derive(Debug, Clone, Default)]
pub struct sizeSummary {
    pub totalSize: i64,
    pub versions: u64,
    pub deleteMarkers: u64,
    pub replicatedSize: i64,
    pub replicatedCount: i64,
    pub pendingSize: i64,
    pub failedSize: i64,
    pub replicaSize: i64,
    pub replicaCount: i64,
    pub pendingCount: u64,
    pub failedCount: u64,
    pub replTargetStats: HashMap<String, replTargetSizeSummary>,
    pub tiers: HashMap<String, tierStats>,
}

// replTargetSizeSummary holds summary of replication stats by target
#[derive(Debug, Clone, Default)]
pub struct replTargetSizeSummary {
    pub replicatedSize: i64,
    pub replicatedCount: i64,
    pub pendingSize: i64,
    pub failedSize: i64,
    pub pendingCount: u64,
    pub failedCount: u64,
}

pub const dataScannerForceCompactAtFolders: usize = 250_000; // Compact when this many subfolders in a single folder (even top level).

#[derive(Debug, Clone, Default)]
pub struct replicationConfig {
    pub Config: Option<replication::Config>,
    pub remotes: Option<madmin::BucketTargets>,
}

pub const dataUsageRoot: &str = s3lite_kernel::domain::kernel::objnames::SlashSeparator;

impl replicationConfig {
    pub fn Empty(&self) -> bool {
        self.Config.is_none()
    }

    pub fn Replicate(&self, opts: &replication::ObjectOpts) -> bool {
        self.Config.as_ref().unwrap().Replicate(opts)
    }
}
