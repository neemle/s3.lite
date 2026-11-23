//! Peer REST route constants.
//! The literals are the values of the Go build (go-src cmd/peer-rest-common.go), copied at port time; a change is a wire break.
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_ACCESS_KEY, PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_CONCURRENT,
    PEER_REST_DEP_ID, PEER_REST_DISK, PEER_REST_DRY_RUN, PEER_REST_DURATION,
    PEER_REST_ENABLE_MULTIPART, PEER_REST_ENABLE_SHA256, PEER_REST_EXEC_AT, PEER_REST_GROUP,
    PEER_REST_HOST, PEER_REST_IS_GROUP, PEER_REST_JOB_ID, PEER_REST_LOG_MASK,
    PEER_REST_METHOD_COMMIT_BINARY, PEER_REST_METHOD_DEV_NULL,
    PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA, PEER_REST_METHOD_DRIVE_SPEED_TEST,
    PEER_REST_METHOD_GET_REPLICATION_MRF, PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF,
    PEER_REST_METHOD_SPEED_TEST, PEER_REST_METHOD_START_PROFILING, PEER_REST_METHOD_VERIFY_BINARY,
    PEER_REST_METRICS, PEER_REST_METRICS_TYPES, PEER_REST_PATH, PEER_REST_POLICY, PEER_REST_PREFIX,
    PEER_REST_PROFILER, PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_SIGNAL,
    PEER_REST_SIZE, PEER_REST_START_REBALANCE, PEER_REST_STORAGE_CLASS, PEER_REST_SUB_SYS,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE, PEER_REST_VERSION, PEER_REST_VERSION_PREFIX, RESTART_UPDATE_DELAY,
};

/// (name, value in this crate, value on the wire)
const WIRE: &[(&str, &str, &str)] = &[
    ("peerRESTVersion", PEER_REST_VERSION, "v39"),
    ("peerRESTMethodHealth", PEER_REST_METHOD_HEALTH, "/health"),
    ("peerRESTMethodVerifyBinary", PEER_REST_METHOD_VERIFY_BINARY, "/verifybinary"),
    ("peerRESTMethodCommitBinary", PEER_REST_METHOD_COMMIT_BINARY, "/commitbinary"),
    ("peerRESTMethodStartProfiling", PEER_REST_METHOD_START_PROFILING, "/startprofiling"),
    ("peerRESTMethodDownloadProfilingData", PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA, "/downloadprofilingdata"),
    ("peerRESTMethodSpeedTest", PEER_REST_METHOD_SPEED_TEST, "/speedtest"),
    ("peerRESTMethodDriveSpeedTest", PEER_REST_METHOD_DRIVE_SPEED_TEST, "/drivespeedtest"),
    ("peerRESTMethodDevNull", PEER_REST_METHOD_DEV_NULL, "/devnull"),
    ("peerRESTMethodNetperf", PEER_REST_METHOD_NETPERF, "/netperf"),
    ("peerRESTMethodGetReplicationMRF", PEER_REST_METHOD_GET_REPLICATION_MRF, "/getreplicationmrf"),
    ("peerRESTBucket", PEER_REST_BUCKET, "bucket"),
    ("peerRESTBuckets", PEER_REST_BUCKETS, "buckets"),
    ("peerRESTUser", PEER_REST_USER, "user"),
    ("peerRESTGroup", PEER_REST_GROUP, "group"),
    ("peerRESTUserTemp", PEER_REST_USER_TEMP, "user-temp"),
    ("peerRESTPolicy", PEER_REST_POLICY, "policy"),
    ("peerRESTUserOrGroup", PEER_REST_USER_OR_GROUP, "user-or-group"),
    ("peerRESTUserType", PEER_REST_USER_TYPE, "user-type"),
    ("peerRESTIsGroup", PEER_REST_IS_GROUP, "is-group"),
    ("peerRESTSignal", PEER_REST_SIGNAL, "signal"),
    ("peerRESTSubSys", PEER_REST_SUB_SYS, "sub-sys"),
    ("peerRESTProfiler", PEER_REST_PROFILER, "profiler"),
    ("peerRESTSize", PEER_REST_SIZE, "size"),
    ("peerRESTConcurrent", PEER_REST_CONCURRENT, "concurrent"),
    ("peerRESTDuration", PEER_REST_DURATION, "duration"),
    ("peerRESTStorageClass", PEER_REST_STORAGE_CLASS, "storage-class"),
    ("peerRESTEnableSha256", PEER_REST_ENABLE_SHA256, "enableSha256"),
    ("peerRESTEnableMultipart", PEER_REST_ENABLE_MULTIPART, "enableMultipart"),
    ("peerRESTAccessKey", PEER_REST_ACCESS_KEY, "access-key"),
    ("peerRESTMetricsTypes", PEER_REST_METRICS_TYPES, "types"),
    ("peerRESTDisk", PEER_REST_DISK, "disk"),
    ("peerRESTHost", PEER_REST_HOST, "host"),
    ("peerRESTJobID", PEER_REST_JOB_ID, "job-id"),
    ("peerRESTDepID", PEER_REST_DEP_ID, "depID"),
    ("peerRESTStartRebalance", PEER_REST_START_REBALANCE, "start-rebalance"),
    ("peerRESTMetrics", PEER_REST_METRICS, "metrics"),
    ("peerRESTDryRun", PEER_REST_DRY_RUN, "dry-run"),
    ("peerRESTUploadID", PEER_REST_UPLOAD_ID, "up-id"),
    ("peerRESTURL", PEER_RESTURL, "url"),
    ("peerRESTSha256Sum", PEER_REST_SHA256_SUM, "sha256sum"),
    ("peerRESTReleaseInfo", PEER_REST_RELEASE_INFO, "releaseinfo"),
    ("peerRESTExecAt", PEER_REST_EXEC_AT, "exec-at"),
    ("peerRESTLogMask", PEER_REST_LOG_MASK, "log-mask"),
    ("peerRESTVersionPrefix", PEER_REST_VERSION_PREFIX, "/v39"),
    ("peerRESTPrefix", PEER_REST_PREFIX, "/minio/peer"),
    ("peerRESTPath", PEER_REST_PATH, "/minio/peer/v39"),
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
    assert_eq!(PEER_REST_VERSION, "v39");
    assert_eq!(PEER_REST_VERSION_PREFIX, format!("/{PEER_REST_VERSION}"));
    assert_eq!(PEER_REST_PREFIX, "/minio/peer");
    assert_eq!(PEER_REST_PATH, format!("{PEER_REST_PREFIX}{PEER_REST_VERSION_PREFIX}"));
}

#[test]
fn peer_route_suffixes_are_slash_prefixed_and_unique() {
    let routes: Vec<_> = wire_table().into_iter().filter(|(n, _, _)| n.starts_with("peerRESTMethod")).collect();
    assert!(routes.iter().all(|(_, path, _)| path.starts_with('/')));
    let unique: std::collections::HashSet<_> = routes.iter().map(|(_, path, _)| *path).collect();
    assert_eq!(unique.len(), routes.len());
}

#[test]
fn restart_update_delay_is_250_ms() {
    assert_eq!(RESTART_UPDATE_DELAY, std::time::Duration::from_millis(250));
}
