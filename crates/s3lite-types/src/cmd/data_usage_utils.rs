//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::reloc::usage_cache::AllTierStats;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// BucketTargetUsageInfo - bucket target usage info provides
// - replicated size for all objects sent to this target
// - replica size for all objects received from this target
// - replication pending size for all objects pending replication to this target
// - replication failed size for all objects failed replication to this target
// - replica pending count
// - replica failed count
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketTargetUsageInfo {
    #[serde(rename = "objectsPendingReplicationTotalSize", default)]
    pub replication_pending_size: u64,
    #[serde(rename = "objectsFailedReplicationTotalSize", default)]
    pub replication_failed_size: u64,
    #[serde(rename = "objectsReplicatedTotalSize", default)]
    pub replicated_size: u64,
    #[serde(rename = "objectReplicaTotalSize", default)]
    pub replica_size: u64,
    #[serde(rename = "objectsPendingReplicationCount", default)]
    pub replication_pending_count: u64,
    #[serde(rename = "objectsFailedReplicationCount", default)]
    pub replication_failed_count: u64,
    #[serde(rename = "objectsReplicatedCount", default)]
    pub replicated_count: u64,
}

// BucketUsageInfo - bucket usage info provides
// - total size of the bucket
// - total objects in a bucket
// - object size histogram per bucket
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketUsageInfo {
    #[serde(rename = "size", default)]
    pub size: u64,
    // Following five fields suffixed with V1 are here for backward compatibility
    // Total Size for objects that have not yet been replicated
    #[serde(rename = "objectsPendingReplicationTotalSize", default)]
    pub replication_pending_size_v1: u64,
    // Total size for objects that have witness one or more failures and will be retried
    #[serde(rename = "objectsFailedReplicationTotalSize", default)]
    pub replication_failed_size_v1: u64,
    // Total size for objects that have been replicated to destination
    #[serde(rename = "objectsReplicatedTotalSize", default)]
    pub replicated_size_v1: u64,
    // Total number of objects pending replication
    #[serde(rename = "objectsPendingReplicationCount", default)]
    pub replication_pending_count_v1: u64,
    // Total number of objects that failed replication
    #[serde(rename = "objectsFailedReplicationCount", default)]
    pub replication_failed_count_v1: u64,

    #[serde(rename = "objectsCount", default)]
    pub objects_count: u64,
    #[serde(rename = "objectsSizesHistogram", default, deserialize_with = "null_default")]
    pub object_sizes_histogram: HashMap<String, u64>,
    #[serde(rename = "objectsVersionsHistogram", default, deserialize_with = "null_default")]
    pub object_versions_histogram: HashMap<String, u64>,
    #[serde(rename = "versionsCount", default)]
    pub versions_count: u64,
    #[serde(rename = "deleteMarkersCount", default)]
    pub delete_markers_count: u64,
    #[serde(rename = "objectReplicaTotalSize", default)]
    pub replica_size: u64,
    #[serde(rename = "objectReplicaCount", default)]
    pub replica_count: u64,
    #[serde(rename = "objectsReplicationInfo", default, deserialize_with = "null_default", serialize_with = "null_if_empty")]
    pub replication_info: HashMap<String, BucketTargetUsageInfo>,
}

// DataUsageInfo represents data usage stats of the underlying Object API
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DataUsageInfo {
    #[serde(rename = "capacity", default, skip_serializing_if = "is_zero_u64")]
    pub total_capacity: u64,
    #[serde(rename = "usedCapacity", default, skip_serializing_if = "is_zero_u64")]
    pub total_used_capacity: u64,
    #[serde(rename = "freeCapacity", default, skip_serializing_if = "is_zero_u64")]
    pub total_free_capacity: u64,

    // LastUpdate is the timestamp of when the data usage info was last updated.
    // This does not indicate a full scan.
    #[serde(rename = "lastUpdate", default, with = "s3lite_time::go_json")]
    pub last_update: Timestamp,

    // Objects total count across all buckets
    #[serde(rename = "objectsCount", default)]
    pub objects_total_count: u64,

    // Versions total count across all buckets
    #[serde(rename = "versionsCount", default)]
    pub versions_total_count: u64,

    // Delete markers total count across all buckets
    #[serde(rename = "deleteMarkersCount", default)]
    pub delete_markers_total_count: u64,

    // Objects total size across all buckets
    #[serde(rename = "objectsTotalSize", default)]
    pub objects_total_size: u64,
    #[serde(rename = "objectsReplicationInfo", default, deserialize_with = "null_default", serialize_with = "null_if_empty")]
    pub replication_info: HashMap<String, BucketTargetUsageInfo>,

    // Total number of buckets in this cluster
    #[serde(rename = "bucketsCount", default)]
    pub buckets_count: u64,

    // Buckets usage info provides following information across all buckets
    // - total size of the bucket
    // - total objects in a bucket
    // - object size histogram per bucket
    #[serde(rename = "bucketsUsageInfo", default, deserialize_with = "null_default")]
    pub buckets_usage: HashMap<String, BucketUsageInfo>,
    // Deprecated kept here for backward compatibility reasons.
    #[serde(rename = "bucketsSizes", default, deserialize_with = "null_default")]
    pub bucket_sizes: HashMap<String, u64>,

    // TierStats contains per-tier stats of all configured remote tiers
    #[serde(rename = "tierStats", default, skip_serializing_if = "Option::is_none")]
    pub tier_stats: Option<Box<AllTierStats>>,
}

// Go encodes nil maps as JSON `null` (e.g. "objectsReplicationInfo": null for a bucket without replication), which
// serde's `default` alone rejects: read such values as the empty/default value, like encoding/json does.
fn null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

// Go only allocates the replication map when a target exists: an empty (nil) map is encoded as `null`, never `{}`.
fn null_if_empty<S, V>(map: &HashMap<String, V>, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    V: Serialize,
{
    if map.is_empty() { serializer.serialize_none() } else { map.serialize(serializer) }
}

fn is_zero_u64(value: &u64) -> bool {
    *value == 0
}
