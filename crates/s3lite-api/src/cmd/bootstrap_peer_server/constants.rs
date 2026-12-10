use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::grid;
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use crate::cmd::bootstrap_peer_server::binary_checksum::get_binary_checksum;

// skipEnvs lists the variables (primary spelling) that are not compared between the nodes: credentials and per-node settings.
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
    names.insert(s3lite_kernel::domain::kernel::metaprefix::ENV_INTERNAL_META_PREFIX); // travels under its own name, see getServerSystemCfg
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

pub(crate) static BINARY_CHECKSUM: LazyLock<String> = LazyLock::new(get_binary_checksum);
