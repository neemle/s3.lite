use crate::{
    ERR_SERVER_NOT_INITIALIZED, ERR_SITE_REPLICATION_INVALID_REQUEST, SRError,
    SYS_CONFIG_PREFIX, sr_cause,
};
use anyhow::anyhow;
use std::sync::LazyLock;
use crate::site_replication::cors_replication_state_kind::CorsReplicationStateKind;

pub const SR_STATE_PREFIX: &str = const_format::concatcp!(SYS_CONFIG_PREFIX, "/site-replication");

pub const SR_STATE_FILE: &str = "state.json";

pub const SR_STATE_FORMAT_VERSION1: i32 = 1;

pub static ERR_SR_CANNOT_JOIN: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("this site is already configured for site-replication")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_DUPLICATE_SITES: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("duplicate sites provided for site-replication")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_SELF_NOT_FOUND: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("none of the given sites correspond to the current one")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_REQUESTOR_NOT_FOUND: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("requesting site not found in site replication config")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_RESYNC_STARTED: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("site replication resync is already in progress")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_RESYNC_CANCELED: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("site replication resync is already canceled")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_RESYNC_TO_SELF: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("invalid peer specified - cannot resync to self")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_OBJECT_LAYER_NOT_READY: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("object layer not ready")),
    code: ERR_SERVER_NOT_INITIALIZED,
});

pub const MAKE_BUCKET_WITH_VERSION: &str = "MakeBucketWithVersioning";

pub const CONFIGURE_REPLICATION: &str = "ConfigureReplication";

pub const DELETE_BUCKET: &str = "DeleteBucket";

pub const REPLICATE_IAM_ITEM: &str = "SRPeerReplicateIAMItem";

pub const REPLICATE_BUCKET_METADATA: &str = "SRPeerReplicateBucketMeta";

pub const SITE_REPLICATION_EDIT: &str = "SiteReplicationEdit";

pub const CORS_REPLICATION_BASELINE: CorsReplicationStateKind = 0;

pub const CORS_REPLICATION_LIVE: CorsReplicationStateKind = 1;

pub const CORS_REPLICATION_TOMBSTONE: CorsReplicationStateKind = 2;

pub const REPLICATION_STATUS_FIELD: &str = "ReplicationStatus";

/// errSRStaleBucketCreate: the create request is older than the bucket's deletion tombstone on this site.
pub static ERR_SR_STALE_BUCKET_CREATE: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("bucket create is older than the bucket deletion on this site")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});
