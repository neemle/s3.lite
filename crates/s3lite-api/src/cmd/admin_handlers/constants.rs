use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;

// Go stdlib errors: Is / As / Join

 // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`

 // time.ParseDuration / Round
 // io.CopyN / io.EOF
 // context.WithCancel / WithTimeout / Background
 // os.FileMode
 // net/url
 // github.com/klauspost/compress/zip
 // github.com/dustin/go-humanize
 // github.com/zeebo/xxh3
 // github.com/secure-io/sio-go
 // hash/crc32
 // path
 // path/filepath
 // runtime















pub(crate) const KUBERNETES_VERSION_ENDPOINT: &str = "https://kubernetes.default.svc/version";

pub(crate) const ANONYMIZE_PARAM: &str = "anonymize";

pub(crate) const ANONYMIZE_STRICT: &str = "strict";

// Only valid query params for mgmt admin APIs.
pub(crate) const MGMT_BUCKET: &str = "bucket";

pub(crate) const MGMT_PREFIX: &str = "prefix";

pub(crate) const MGMT_CLIENT_TOKEN: &str = "clientToken";

pub(crate) const MGMT_FORCE_START: &str = "forceStart";

pub(crate) const MGMT_FORCE_STOP: &str = "forceStop";

/// The largest body of a heal call (the heal options) the server reads.
pub(crate) const MAX_HEAL_BODY_SIZE: usize = 1 << 20;

/// How long a heal call waits for the start of the heal before it keeps the connection alive with filler bytes.
pub(super) const HEAL_KEEP_ALIVE: Duration = Duration::from_secs(10);

/// The status of a reply that tells the caller may not run the speed test.
pub(super) const STATUS_FORBIDDEN: i32 = 403;

/// The status of a reply that tells the cluster has no room for the speed test.
pub(super) const STATUS_INSUFFICIENT_STORAGE: i32 = 507;

/// How often a speed test stream repeats its last result, so the client does not disconnect.
pub(super) const SPEED_TEST_BEAT: Duration = Duration::from_millis(500);

/// How long a part of the info of the cluster may take.
pub(super) const OPERATION_TIMEOUT: Duration = Duration::from_secs(10);

/// Server start command regex groups:
/// 1 - s3lite server (or the legacy s3.lite command)
/// 2 - flags e.g. `--address :9000 --certs-dir /etc/s3.lite/certs`
/// 3 - pool args e.g. `https://node{01...16}.domain/data/disk{001...204} https://node{17...32}.domain/data/disk{001...204}`
pub(super) static SERVER_COMMAND: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(.*s3lite\s+server\s+|.*silo\s+server\s+|.*minio\s+server\s+)(--[^\s]+\s+[^\s]+\s+)*(.*)").unwrap());

/// Ellipses pattern in pool args. Regex groups:
/// 1 - server prefix
/// 2 - number sequence for servers
/// 3 - server suffix
/// 4 - drive prefix (starting with /)
/// 5 - number sequence for drives
/// 6 - drive suffix
// TODO(port): Go RE2 pattern; `...` in the Go regex is three any-chars
pub(super) static POOL_ARGUMENT: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"([^\s^{]*)(\{\d+...\d+\})?([^\s^{^/]*)(/[^\s^{]*)(\{\d+...\d+\})?([^\s]*)").unwrap());
