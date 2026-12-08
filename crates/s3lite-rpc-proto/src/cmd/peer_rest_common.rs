//! PORT OF go-src/cmd/peer-rest-common.go (84 lines)
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use std::time::Duration;

pub const PEER_REST_VERSION: &str = "v39"; // add more flags to speedtest API
pub const PEER_REST_VERSION_PREFIX: &str = const_format::concatcp!(SLASH_SEPARATOR, PEER_REST_VERSION);
/// `/{vendor}/peer`, below the reserved bucket path.
pub static PEER_REST_PREFIX: Ident = Ident::path("/peer");
/// [`PEER_REST_PREFIX`] with the version of the calls.
pub static PEER_REST_PATH: Ident = Ident::path(const_format::concatcp!("/peer", PEER_REST_VERSION_PREFIX));

pub const PEER_REST_METHOD_HEALTH: &str = "/health";
pub const PEER_REST_METHOD_VERIFY_BINARY: &str = "/verifybinary";
pub const PEER_REST_METHOD_COMMIT_BINARY: &str = "/commitbinary";
pub const PEER_REST_METHOD_START_PROFILING: &str = "/startprofiling";
pub const PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA: &str = "/downloadprofilingdata";
pub const PEER_REST_METHOD_SPEED_TEST: &str = "/speedtest";
pub const PEER_REST_METHOD_DRIVE_SPEED_TEST: &str = "/drivespeedtest";
pub const PEER_REST_METHOD_DEV_NULL: &str = "/devnull";
pub const PEER_REST_METHOD_NETPERF: &str = "/netperf";
pub const PEER_REST_METHOD_GET_REPLICATION_MRF: &str = "/getreplicationmrf";

pub const PEER_REST_BUCKET: &str = "bucket";
pub const PEER_REST_BUCKETS: &str = "buckets";
pub const PEER_REST_USER: &str = "user";
pub const PEER_REST_GROUP: &str = "group";
pub const PEER_REST_USER_TEMP: &str = "user-temp";
pub const PEER_REST_POLICY: &str = "policy";
pub const PEER_REST_USER_OR_GROUP: &str = "user-or-group";
pub const PEER_REST_USER_TYPE: &str = "user-type";
pub const PEER_REST_IS_GROUP: &str = "is-group";
pub const PEER_REST_SIGNAL: &str = "signal";
pub const PEER_REST_SUB_SYS: &str = "sub-sys";
pub const PEER_REST_PROFILER: &str = "profiler";
pub const PEER_REST_SIZE: &str = "size";
pub const PEER_REST_CONCURRENT: &str = "concurrent";
pub const PEER_REST_DURATION: &str = "duration";
pub const PEER_REST_STORAGE_CLASS: &str = "storage-class";
pub const PEER_REST_ENABLE_SHA256: &str = "enableSha256";
pub const PEER_REST_ENABLE_MULTIPART: &str = "enableMultipart";
pub const PEER_REST_ACCESS_KEY: &str = "access-key";
pub const PEER_REST_METRICS_TYPES: &str = "types";
pub const PEER_REST_DISK: &str = "disk";
pub const PEER_REST_HOST: &str = "host";
pub const PEER_REST_JOB_ID: &str = "job-id";
pub const PEER_REST_DEP_ID: &str = "depID";
pub const PEER_REST_START_REBALANCE: &str = "start-rebalance";
pub const PEER_REST_METRICS: &str = "metrics";
pub const PEER_REST_DRY_RUN: &str = "dry-run";
pub const PEER_REST_UPLOAD_ID: &str = "up-id";

pub const PEER_RESTURL: &str = "url";
pub const PEER_REST_SHA256_SUM: &str = "sha256sum";
pub const PEER_REST_RELEASE_INFO: &str = "releaseinfo";
pub const PEER_REST_EXEC_AT: &str = "exec-at";

pub const PEER_REST_LOG_MASK: &str = "log-mask";

pub const RESTART_UPDATE_DELAY: Duration = Duration::from_millis(250);
