use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use rand::RngExt;
use md5::Digest;
use s3lite_ctx::Ctx;
use crate::pkg::{env, set};
use crate::internal::{grid, logger};
use s3lite_kernel::pkg::envname;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use crate::cmd::bootstrap_peer_server::server_system_config::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::binary_checksum::{declared_binary_checksum, get_binary_checksum};

// skipEnvs lists the variables (primary spelling) that are not compared between the nodes: credentials, per-node settings
// and the variables that only s3.lite knows (a Go peer never sends them, so comparing them would reject every Go peer).
pub static SKIP_ENVS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    let mut names = HashSet::new();
    names.insert("S3LITE_OPTS");
    names.insert("S3LITE_CERT_PASSWD");
    names.insert("S3LITE_SERVER_DEBUG");
    names.insert("S3LITE_DSYNC_TRACE");
    names.insert("S3LITE_ROOT_USER");
    names.insert("S3LITE_ROOT_PASSWORD");
    names.insert("S3LITE_ACCESS_KEY");
    names.insert("S3LITE_SECRET_KEY");
    names.insert("S3LITE_OPERATOR_VERSION");
    names.insert("S3LITE_VSPHERE_PLUGIN_VERSION");
    names.insert("S3LITE_CI_CD");
    names.insert(BOOTSTRAP_GO_CHECKSUM_ENV);
    names.insert(s3lite_kernel::domain::kernel::sysdirs::ENV_SYS_DIR); // travels under its own name, see getServerSystemCfg
    names.insert(s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX); // likewise
    names.insert("S3LITE_S3CLIENT_TRACE");
    names.insert("S3LITE_DEFAULT_BUCKETS");
    names.insert("S3LITE_DEFAULT_ACCESS_KEY");
    names.insert("S3LITE_DEFAULT_SECRET_KEY");
    names
});

pub(crate) static SERVER_VERIFY_HANDLER: LazyLock<grid::SingleHandler<grid::MSS, ServerSystemConfig>> = LazyLock::new(|| {
    grid::new_single_handler::<grid::MSS, ServerSystemConfig>(
        grid::HANDLER_SERVER_VERIFY,
        Arc::new(grid::new_mss),
        Arc::new(ServerSystemConfig::default),
    )
});

// bootstrapGoChecksumEnv declares a MIXED Go/Rust deployment. s3.lite compares the MD5 of the executable between all
// nodes (ServerSystemConfig.Checksum, see Diff) and a Rust binary can never have the MD5 of the Go binary, so without
// a policy no Go node would accept a Rust node and the other way round (as soon as a node has no peer of its own
// implementation: Go needs len(peers)/2 verified peers). The operator declares the MD5 of the Go binary the deployment
// is rolled over from (`md5sum $(which s3.lite)`): a Rust node then reports and expects exactly that checksum, i.e. it
// is treated as "the same build" by the Go nodes (which compare against their own MD5) and by the other Rust nodes.
// Everything else Diff compares (number of endpoints, endpoint command lines, environment) stays enforced.
// Not set: the real MD5 of this executable is used, as in Go. The variable is listed in skipEnvs: the compared environment
// is every variable of the family, and a variable that no Go peer has made a Rust node report an extra entry (found by the
// 4 node mixed run: every Go peer was then rejected with "Missing environment values").
pub const BOOTSTRAP_GO_CHECKSUM_ENV: &str = "S3LITE_BOOTSTRAP_GO_CHECKSUM";

pub(crate) static BINARY_CHECKSUM: LazyLock<String> = LazyLock::new(|| declared_binary_checksum().unwrap_or_else(get_binary_checksum));
