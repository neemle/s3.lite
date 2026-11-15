//! Peer REST route constants.
//! The literals are the values of the Go build (go-src cmd/peer-rest-common.go), copied at port time; a change is a wire break.
use s3lite_rpc_proto::cmd::*;

/// (name, value in this crate, value on the wire)
const WIRE: &[(&str, &str, &str)] = &[
    ("peerRESTVersion", peerRESTVersion, "v39"),
    ("peerRESTMethodHealth", peerRESTMethodHealth, "/health"),
    ("peerRESTMethodVerifyBinary", peerRESTMethodVerifyBinary, "/verifybinary"),
    ("peerRESTMethodCommitBinary", peerRESTMethodCommitBinary, "/commitbinary"),
    ("peerRESTMethodStartProfiling", peerRESTMethodStartProfiling, "/startprofiling"),
    ("peerRESTMethodDownloadProfilingData", peerRESTMethodDownloadProfilingData, "/downloadprofilingdata"),
    ("peerRESTMethodSpeedTest", peerRESTMethodSpeedTest, "/speedtest"),
    ("peerRESTMethodDriveSpeedTest", peerRESTMethodDriveSpeedTest, "/drivespeedtest"),
    ("peerRESTMethodDevNull", peerRESTMethodDevNull, "/devnull"),
    ("peerRESTMethodNetperf", peerRESTMethodNetperf, "/netperf"),
    ("peerRESTMethodGetReplicationMRF", peerRESTMethodGetReplicationMRF, "/getreplicationmrf"),
    ("peerRESTBucket", peerRESTBucket, "bucket"),
    ("peerRESTBuckets", peerRESTBuckets, "buckets"),
    ("peerRESTUser", peerRESTUser, "user"),
    ("peerRESTGroup", peerRESTGroup, "group"),
    ("peerRESTUserTemp", peerRESTUserTemp, "user-temp"),
    ("peerRESTPolicy", peerRESTPolicy, "policy"),
    ("peerRESTUserOrGroup", peerRESTUserOrGroup, "user-or-group"),
    ("peerRESTUserType", peerRESTUserType, "user-type"),
    ("peerRESTIsGroup", peerRESTIsGroup, "is-group"),
    ("peerRESTSignal", peerRESTSignal, "signal"),
    ("peerRESTSubSys", peerRESTSubSys, "sub-sys"),
    ("peerRESTProfiler", peerRESTProfiler, "profiler"),
    ("peerRESTSize", peerRESTSize, "size"),
    ("peerRESTConcurrent", peerRESTConcurrent, "concurrent"),
    ("peerRESTDuration", peerRESTDuration, "duration"),
    ("peerRESTStorageClass", peerRESTStorageClass, "storage-class"),
    ("peerRESTEnableSha256", peerRESTEnableSha256, "enableSha256"),
    ("peerRESTEnableMultipart", peerRESTEnableMultipart, "enableMultipart"),
    ("peerRESTAccessKey", peerRESTAccessKey, "access-key"),
    ("peerRESTMetricsTypes", peerRESTMetricsTypes, "types"),
    ("peerRESTDisk", peerRESTDisk, "disk"),
    ("peerRESTHost", peerRESTHost, "host"),
    ("peerRESTJobID", peerRESTJobID, "job-id"),
    ("peerRESTDepID", peerRESTDepID, "depID"),
    ("peerRESTStartRebalance", peerRESTStartRebalance, "start-rebalance"),
    ("peerRESTMetrics", peerRESTMetrics, "metrics"),
    ("peerRESTDryRun", peerRESTDryRun, "dry-run"),
    ("peerRESTUploadID", peerRESTUploadID, "up-id"),
    ("peerRESTURL", peerRESTURL, "url"),
    ("peerRESTSha256Sum", peerRESTSha256Sum, "sha256sum"),
    ("peerRESTReleaseInfo", peerRESTReleaseInfo, "releaseinfo"),
    ("peerRESTExecAt", peerRESTExecAt, "exec-at"),
    ("peerRESTListenBucket", peerRESTListenBucket, "bucket"),
    ("peerRESTListenPrefix", peerRESTListenPrefix, "prefix"),
    ("peerRESTListenSuffix", peerRESTListenSuffix, "suffix"),
    ("peerRESTListenEvents", peerRESTListenEvents, "events"),
    ("peerRESTLogMask", peerRESTLogMask, "log-mask"),
    ("peerRESTVersionPrefix", peerRESTVersionPrefix, "/v39"),
    ("peerRESTPrefix", peerRESTPrefix, "/minio/peer"),
    ("peerRESTPath", peerRESTPath, "/minio/peer/v39"),
];

fn wire_table() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    WIRE.iter().copied()
}

#[test]
fn every_peer_constant_has_its_wire_value() {
    for (name, actual, wire) in wire_table() {
        assert_eq!(actual, wire, "{name}");
    }
}

#[test]
fn peer_version_and_paths_compose() {
    assert_eq!(peerRESTVersion, "v39");
    assert_eq!(peerRESTVersionPrefix, format!("/{peerRESTVersion}"));
    assert_eq!(peerRESTPrefix, "/minio/peer");
    assert_eq!(peerRESTPath, format!("{peerRESTPrefix}{peerRESTVersionPrefix}"));
}

#[test]
fn peer_route_suffixes_are_slash_prefixed_and_unique() {
    let routes: Vec<_> = wire_table().into_iter().filter(|(n, _, _)| n.starts_with("peerRESTMethod")).collect();
    assert!(routes.iter().all(|(_, v, _)| v.starts_with('/')));
    let unique: std::collections::HashSet<_> = routes.iter().map(|(_, v, _)| *v).collect();
    assert_eq!(unique.len(), routes.len());
}

#[test]
fn peer_listen_bucket_shares_the_bucket_key() {
    assert_eq!(peerRESTListenBucket, peerRESTBucket);
}

#[test]
fn restart_update_delay_is_250_ms() {
    assert_eq!(restartUpdateDelay, std::time::Duration::from_millis(250));
}
