use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::cmd::site_replication_types::sr_error::SRError;
use crate::cmd::site_replication_types::sr_site::sr_cause;
use crate::cmd::site_replication_types::sr_stats_on_wire::SrStatsOnWire;

// Access key of service account used for perform cluster-replication
// operations.
pub const SITE_REPLICATOR_SVC_ACC: &str = "site-replicator-0";

pub const SITE_HEAL_TIME_INTERVAL: Duration = Duration::from_secs(30);

pub const SITE_RESYNC_SAVE_INTERVAL: Duration = Duration::from_secs(10);

pub const SITE_RESYNC_META_FORMAT: u16 = 1;

pub const SITE_RESYNC_META_VERSION_V1: u16 = 1;

pub const SITE_RESYNC_META_VERSION: u16 = SITE_RESYNC_META_VERSION_V1;

pub const SITE_RESYNC_PREFIX: &str = const_format::concatcp!(BUCKET_META_PREFIX, "/site-replication/resync");

pub(super) const SR_STATS_FIELDS: &[msgp::FieldDecoder<SrStatsOnWire>] = &[
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SrStatsOnWire::decode_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SrStatsOnWire::decode_replica_count },
    msgp::FieldDecoder { name: "M", bit: 0, decode: SrStatsOnWire::decode_statuses },
];

pub static ERR_SR_PEER_NOT_FOUND: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("peer not found")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_NO_RESYNC: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("no resync in progress")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});

pub static ERR_SR_NOT_ENABLED: LazyLock<SRError> = LazyLock::new(|| SRError {
    cause: sr_cause(anyhow!("site replication is not enabled")),
    code: ERR_SITE_REPLICATION_INVALID_REQUEST,
});
