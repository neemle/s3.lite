//! PORT OF go-src/cmd/peer-rest-common.go (84 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::time::Duration;

pub const peerRESTVersion: &str = "v39"; // add more flags to speedtest API
pub const peerRESTVersionPrefix: &str = const_format::concatcp!(SlashSeparator, peerRESTVersion);
pub const peerRESTPrefix: &str = const_format::concatcp!(minioReservedBucketPath, "/peer");
pub const peerRESTPath: &str = const_format::concatcp!(peerRESTPrefix, peerRESTVersionPrefix);

pub const peerRESTMethodHealth: &str = "/health";
pub const peerRESTMethodVerifyBinary: &str = "/verifybinary";
pub const peerRESTMethodCommitBinary: &str = "/commitbinary";
pub const peerRESTMethodStartProfiling: &str = "/startprofiling";
pub const peerRESTMethodDownloadProfilingData: &str = "/downloadprofilingdata";
pub const peerRESTMethodSpeedTest: &str = "/speedtest";
pub const peerRESTMethodDriveSpeedTest: &str = "/drivespeedtest";
pub const peerRESTMethodDevNull: &str = "/devnull";
pub const peerRESTMethodNetperf: &str = "/netperf";
pub const peerRESTMethodGetReplicationMRF: &str = "/getreplicationmrf";

pub const peerRESTBucket: &str = "bucket";
pub const peerRESTBuckets: &str = "buckets";
pub const peerRESTUser: &str = "user";
pub const peerRESTGroup: &str = "group";
pub const peerRESTUserTemp: &str = "user-temp";
pub const peerRESTPolicy: &str = "policy";
pub const peerRESTUserOrGroup: &str = "user-or-group";
pub const peerRESTUserType: &str = "user-type";
pub const peerRESTIsGroup: &str = "is-group";
pub const peerRESTSignal: &str = "signal";
pub const peerRESTSubSys: &str = "sub-sys";
pub const peerRESTProfiler: &str = "profiler";
pub const peerRESTSize: &str = "size";
pub const peerRESTConcurrent: &str = "concurrent";
pub const peerRESTDuration: &str = "duration";
pub const peerRESTStorageClass: &str = "storage-class";
pub const peerRESTEnableSha256: &str = "enableSha256";
pub const peerRESTEnableMultipart: &str = "enableMultipart";
pub const peerRESTAccessKey: &str = "access-key";
pub const peerRESTMetricsTypes: &str = "types";
pub const peerRESTDisk: &str = "disk";
pub const peerRESTHost: &str = "host";
pub const peerRESTJobID: &str = "job-id";
pub const peerRESTDepID: &str = "depID";
pub const peerRESTStartRebalance: &str = "start-rebalance";
pub const peerRESTMetrics: &str = "metrics";
pub const peerRESTDryRun: &str = "dry-run";
pub const peerRESTUploadID: &str = "up-id";

pub const peerRESTURL: &str = "url";
pub const peerRESTSha256Sum: &str = "sha256sum";
pub const peerRESTReleaseInfo: &str = "releaseinfo";
pub const peerRESTExecAt: &str = "exec-at";

pub const peerRESTListenBucket: &str = "bucket";
pub const peerRESTListenPrefix: &str = "prefix";
pub const peerRESTListenSuffix: &str = "suffix";
pub const peerRESTListenEvents: &str = "events";
pub const peerRESTLogMask: &str = "log-mask";

pub const restartUpdateDelay: Duration = Duration::from_millis(250);
