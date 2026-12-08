//! DOS-83 ops parity: the bucket data-usage summary (`.<vendor>.sys/buckets/.usage.json`) written by the
//! reference server must load (quota enforcement reads it). The reference encodes nil maps as `null`; this used
//! to fail the whole decode ("unable to retrieve usage information ... quota will not be enforced").
use s3lite_types::cmd::DataUsageInfo;

const REFERENCE_USAGE_JSON: &str = r#"{"lastUpdate":"2026-11-13T21:50:00.123456789Z","objectsCount":3,"versionsCount":4,"deleteMarkersCount":1,
"objectsTotalSize":1536,"objectsReplicationInfo":null,"bucketsCount":2,
"bucketsUsageInfo":{
 "quota-bucket":{"size":1024,"objectsPendingReplicationTotalSize":0,"objectsFailedReplicationTotalSize":0,"objectsReplicatedTotalSize":0,
   "objectsPendingReplicationCount":0,"objectsFailedReplicationCount":0,"objectsCount":2,"objectsSizesHistogram":{"LESS_THAN_1024_B":2,"BETWEEN_1024_B_AND_1_MB":0},
   "objectsVersionsHistogram":null,"versionsCount":3,"deleteMarkersCount":1,"objectReplicaTotalSize":0,"objectReplicaCount":0,"objectsReplicationInfo":null},
 "empty":{"size":0,"objectsCount":0,"objectsSizesHistogram":null,"objectsVersionsHistogram":null,"versionsCount":0,"deleteMarkersCount":0,"objectsReplicationInfo":null}},
"bucketsSizes":{"quota-bucket":1024,"empty":0},
"tierStats":{"Tiers":{"COLD":{"TotalSize":65536,"NumVersions":1,"NumObjects":1}}}}"#;

#[test]
fn reference_usage_json_with_null_maps_loads() {
    let dui: DataUsageInfo = serde_json::from_str(REFERENCE_USAGE_JSON).unwrap_or_else(|error| panic!("decode the reference .usage.json: {error}"));
    assert_eq!(dui.buckets_usage.len(), 2);
    assert_eq!(dui.buckets_usage["quota-bucket"].size, 1024);
    assert_eq!(dui.buckets_usage["quota-bucket"].object_sizes_histogram["LESS_THAN_1024_B"], 2);
    assert!(dui.buckets_usage["empty"].object_sizes_histogram.is_empty());
    assert_eq!(dui.bucket_sizes["quota-bucket"], 1024);
    assert!(dui.replication_info.is_empty());
    assert_eq!(dui.tier_stats.as_ref().unwrap().tiers["COLD"].total_size, 65536);
}

#[test]
fn reference_usage_json_null_top_level_maps() {
    let dui: DataUsageInfo = serde_json::from_str(r#"{"lastUpdate":"0001-01-01T00:00:00Z","bucketsUsageInfo":null,"bucketsSizes":null,"objectsReplicationInfo":null}"#).unwrap();
    assert!(dui.buckets_usage.is_empty() && dui.bucket_sizes.is_empty());
}
