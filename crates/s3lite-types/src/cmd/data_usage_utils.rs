//! PORT OF go-src/cmd/data-usage-utils.go (169 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::madmin;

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
    pub ReplicationPendingSize: u64,
    #[serde(rename = "objectsFailedReplicationTotalSize", default)]
    pub ReplicationFailedSize: u64,
    #[serde(rename = "objectsReplicatedTotalSize", default)]
    pub ReplicatedSize: u64,
    #[serde(rename = "objectReplicaTotalSize", default)]
    pub ReplicaSize: u64,
    #[serde(rename = "objectsPendingReplicationCount", default)]
    pub ReplicationPendingCount: u64,
    #[serde(rename = "objectsFailedReplicationCount", default)]
    pub ReplicationFailedCount: u64,
    #[serde(rename = "objectsReplicatedCount", default)]
    pub ReplicatedCount: u64,
}

// BucketUsageInfo - bucket usage info provides
// - total size of the bucket
// - total objects in a bucket
// - object size histogram per bucket
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketUsageInfo {
    #[serde(rename = "size", default)]
    pub Size: u64,
    // Following five fields suffixed with V1 are here for backward compatibility
    // Total Size for objects that have not yet been replicated
    #[serde(rename = "objectsPendingReplicationTotalSize", default)]
    pub ReplicationPendingSizeV1: u64,
    // Total size for objects that have witness one or more failures and will be retried
    #[serde(rename = "objectsFailedReplicationTotalSize", default)]
    pub ReplicationFailedSizeV1: u64,
    // Total size for objects that have been replicated to destination
    #[serde(rename = "objectsReplicatedTotalSize", default)]
    pub ReplicatedSizeV1: u64,
    // Total number of objects pending replication
    #[serde(rename = "objectsPendingReplicationCount", default)]
    pub ReplicationPendingCountV1: u64,
    // Total number of objects that failed replication
    #[serde(rename = "objectsFailedReplicationCount", default)]
    pub ReplicationFailedCountV1: u64,

    #[serde(rename = "objectsCount", default)]
    pub ObjectsCount: u64,
    #[serde(rename = "objectsSizesHistogram", default, deserialize_with = "null_default")]
    pub ObjectSizesHistogram: HashMap<String, u64>,
    #[serde(rename = "objectsVersionsHistogram", default, deserialize_with = "null_default")]
    pub ObjectVersionsHistogram: HashMap<String, u64>,
    #[serde(rename = "versionsCount", default)]
    pub VersionsCount: u64,
    #[serde(rename = "deleteMarkersCount", default)]
    pub DeleteMarkersCount: u64,
    #[serde(rename = "objectReplicaTotalSize", default)]
    pub ReplicaSize: u64,
    #[serde(rename = "objectReplicaCount", default)]
    pub ReplicaCount: u64,
    #[serde(rename = "objectsReplicationInfo", default, deserialize_with = "null_default", serialize_with = "null_if_empty")]
    pub ReplicationInfo: HashMap<String, BucketTargetUsageInfo>,
}

// DataUsageInfo represents data usage stats of the underlying Object API
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DataUsageInfo {
    #[serde(rename = "capacity", default, skip_serializing_if = "is_zero_u64")]
    pub TotalCapacity: u64,
    #[serde(rename = "usedCapacity", default, skip_serializing_if = "is_zero_u64")]
    pub TotalUsedCapacity: u64,
    #[serde(rename = "freeCapacity", default, skip_serializing_if = "is_zero_u64")]
    pub TotalFreeCapacity: u64,

    // LastUpdate is the timestamp of when the data usage info was last updated.
    // This does not indicate a full scan.
    #[serde(rename = "lastUpdate", default, with = "crate::vendor::time::go_json")]
    pub LastUpdate: crate::domain::kernel::gotime::Time,

    // Objects total count across all buckets
    #[serde(rename = "objectsCount", default)]
    pub ObjectsTotalCount: u64,

    // Versions total count across all buckets
    #[serde(rename = "versionsCount", default)]
    pub VersionsTotalCount: u64,

    // Delete markers total count across all buckets
    #[serde(rename = "deleteMarkersCount", default)]
    pub DeleteMarkersTotalCount: u64,

    // Objects total size across all buckets
    #[serde(rename = "objectsTotalSize", default)]
    pub ObjectsTotalSize: u64,
    #[serde(rename = "objectsReplicationInfo", default, deserialize_with = "null_default", serialize_with = "null_if_empty")]
    pub ReplicationInfo: HashMap<String, BucketTargetUsageInfo>,

    // Total number of buckets in this cluster
    #[serde(rename = "bucketsCount", default)]
    pub BucketsCount: u64,

    // Buckets usage info provides following information across all buckets
    // - total size of the bucket
    // - total objects in a bucket
    // - object size histogram per bucket
    #[serde(rename = "bucketsUsageInfo", default, deserialize_with = "null_default")]
    pub BucketsUsage: HashMap<String, BucketUsageInfo>,
    // Deprecated kept here for backward compatibility reasons.
    #[serde(rename = "bucketsSizes", default, deserialize_with = "null_default")]
    pub BucketSizes: HashMap<String, u64>,

    // TierStats contains per-tier stats of all configured remote tiers
    #[serde(rename = "tierStats", default, skip_serializing_if = "Option::is_none")]
    pub TierStats: Option<Box<allTierStats>>,
}

// Go encodes nil maps as JSON `null` (e.g. "objectsReplicationInfo": null for a bucket without replication), which
// serde's `default` alone rejects: read such values as the empty/default value, like encoding/json does.
fn null_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

// Go only allocates the replication map when a target exists: an empty (nil) map is encoded as `null`, never `{}`.
fn null_if_empty<S, V>(m: &HashMap<String, V>, s: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
    V: Serialize,
{
    if m.is_empty() { s.serialize_none() } else { m.serialize(s) }
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}
