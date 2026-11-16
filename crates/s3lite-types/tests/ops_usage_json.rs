//! DOS-83 ops parity: the bucket data-usage summary (`.minio.sys/buckets/.usage.json`) written by the Go server
//! must load (quota enforcement reads it). Go encodes nil maps as `null`; this used to fail the whole decode
//! ("unable to retrieve usage information ... quota will not be enforced").
use s3lite_types::cmd::DataUsageInfo;

const GO_USAGE_JSON: &str = r#"{"lastUpdate":"2026-11-13T21:50:00.123456789Z","objectsCount":3,"versionsCount":4,"deleteMarkersCount":1,
"objectsTotalSize":1536,"objectsReplicationInfo":null,"bucketsCount":2,
"bucketsUsageInfo":{
 "quota-bucket":{"size":1024,"objectsPendingReplicationTotalSize":0,"objectsFailedReplicationTotalSize":0,"objectsReplicatedTotalSize":0,
   "objectsPendingReplicationCount":0,"objectsFailedReplicationCount":0,"objectsCount":2,"objectsSizesHistogram":{"LESS_THAN_1024_B":2,"BETWEEN_1024_B_AND_1_MB":0},
   "objectsVersionsHistogram":null,"versionsCount":3,"deleteMarkersCount":1,"objectReplicaTotalSize":0,"objectReplicaCount":0,"objectsReplicationInfo":null},
 "empty":{"size":0,"objectsCount":0,"objectsSizesHistogram":null,"objectsVersionsHistogram":null,"versionsCount":0,"deleteMarkersCount":0,"objectsReplicationInfo":null}},
"bucketsSizes":{"quota-bucket":1024,"empty":0},
"tierStats":{"Tiers":{"COLD":{"TotalSize":65536,"NumVersions":1,"NumObjects":1}}}}"#;

#[test]
fn go_usage_json_with_null_maps_loads() {
    let dui: DataUsageInfo = serde_json::from_str(GO_USAGE_JSON).unwrap_or_else(|e| panic!("decode Go .usage.json: {e}"));
    assert_eq!(dui.BucketsUsage.len(), 2);
    assert_eq!(dui.BucketsUsage["quota-bucket"].Size, 1024);
    assert_eq!(dui.BucketsUsage["quota-bucket"].ObjectSizesHistogram["LESS_THAN_1024_B"], 2);
    assert!(dui.BucketsUsage["empty"].ObjectSizesHistogram.is_empty());
    assert_eq!(dui.BucketSizes["quota-bucket"], 1024);
    assert!(dui.ReplicationInfo.is_empty());
    assert_eq!(dui.TierStats.as_ref().unwrap().Tiers["COLD"].TotalSize, 65536);
}

#[test]
fn go_usage_json_null_top_level_maps() {
    let dui: DataUsageInfo = serde_json::from_str(r#"{"lastUpdate":"0001-01-01T00:00:00Z","bucketsUsageInfo":null,"bucketsSizes":null,"objectsReplicationInfo":null}"#).unwrap();
    assert!(dui.BucketsUsage.is_empty() && dui.BucketSizes.is_empty());
}
