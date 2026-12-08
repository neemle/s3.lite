use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use crate::prelude::*;
use std::sync::LazyLock;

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
    LazyLock::new(|| server_command(vendor::active()));

/// [`SERVER_COMMAND`] under `vendor`, whose server command is recognised beside the product's own.
pub(crate) fn server_command(vendor: &Vendor) -> regex::Regex {
    let pattern = format!(r"^(.*s3lite\s+server\s+|.*silo\s+server\s+|.*{}\s+server\s+)(--[^\s]+\s+[^\s]+\s+)*(.*)", vendor.name());
    regex::Regex::new(&pattern).expect("a vendor name needs no escaping in a pattern")
}

/// The health report data types of the server's configuration and of its info: `{vendor}config` and `{vendor}info`.
pub(crate) static HEALTH_DATA_TYPE_SRV_CONFIG: Ident = Ident::name("config");
pub(crate) static HEALTH_DATA_TYPE_SRV_INFO: Ident = Ident::name("info");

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
