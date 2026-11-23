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
use crate::reloc::usage_cache::object_histogram_interval::ObjectHistogramInterval;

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

pub const DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS: usize = 250_000;

pub const DATA_USAGE_ROOT: &str = s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;

// dataUsageCacheVer indicates the cache version.
// Bumping the cache version will drop data from previous versions
// and write new data with the new version.
pub(crate) const DATA_USAGE_CACHE_VER_CURRENT: u8 = 8;

pub(crate) const DATA_USAGE_CACHE_VER_V9: u8 = 9;

// Retired access-tier cache; only adds the ignored "hts" entry key.
pub(crate) const DATA_USAGE_CACHE_VER_V7: u8 = 7;

pub(crate) const DATA_USAGE_CACHE_VER_V6: u8 = 6;

pub(crate) const DATA_USAGE_CACHE_VER_V5: u8 = 5;

pub(crate) const DATA_USAGE_CACHE_VER_V4: u8 = 4;

pub(crate) const DATA_USAGE_CACHE_VER_V3: u8 = 3;

pub(crate) const DATA_USAGE_CACHE_VER_V2: u8 = 2;

pub(crate) const DATA_USAGE_CACHE_VER_V1: u8 = 1;
