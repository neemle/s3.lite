use crate::cmd::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::cmd::site_replication_types::sr_error::SRError;
use crate::cmd::site_replication_types::sr_metrics_summary::SRMetricsSummary;
use crate::cmd::site_replication_types::sr_site::sr_cause;
use crate::cmd::site_replication_types::sr_metric::SRMetric;
use crate::cmd::site_replication_types::sr_status::SRStatus;
use crate::cmd::site_replication_types::site_resync_status::SiteResyncStatus;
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

pub(super) const SR_METRICS_SUMMARY_FIELDS: &[msgp::FieldDecoder<SRMetricsSummary>] = &[
    msgp::FieldDecoder { name: "ActiveWorkers", bit: 0, decode: SRMetricsSummary::decode_field_active_workers },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SRMetricsSummary::decode_field_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SRMetricsSummary::decode_field_replica_count },
    msgp::FieldDecoder { name: "Queued", bit: 0, decode: SRMetricsSummary::decode_field_queued },
    msgp::FieldDecoder { name: "Proxied", bit: 0, decode: SRMetricsSummary::decode_field_proxied },
    msgp::FieldDecoder { name: "Metrics", bit: 0, decode: SRMetricsSummary::decode_field_metrics },
    msgp::FieldDecoder { name: "Uptime", bit: 0, decode: SRMetricsSummary::decode_field_uptime },
];

pub(super) const SR_STATS_FIELDS: &[msgp::FieldDecoder<SrStatsOnWire>] = &[
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: SrStatsOnWire::decode_replica_size },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: SrStatsOnWire::decode_replica_count },
    msgp::FieldDecoder { name: "M", bit: 0, decode: SrStatsOnWire::decode_statuses },
];

pub(super) const SR_METRIC_FIELDS: &[msgp::FieldDecoder<SRMetric>] = &[
    msgp::FieldDecoder { name: "DeploymentID", bit: 0, decode: SRMetric::decode_field_deployment_id },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRMetric::decode_field_endpoint },
    msgp::FieldDecoder { name: "TotalDowntime", bit: 0, decode: SRMetric::decode_field_total_downtime },
    msgp::FieldDecoder { name: "LastOnline", bit: 0, decode: SRMetric::decode_field_last_online },
    msgp::FieldDecoder { name: "Online", bit: 0, decode: SRMetric::decode_field_online },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRMetric::decode_field_latency },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRMetric::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRMetric::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRMetric::decode_field_failed },
];

pub(super) const SR_STATUS_FIELDS: &[msgp::FieldDecoder<SRStatus>] = &[
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: SRStatus::decode_field_replicated_size },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: SRStatus::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: SRStatus::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: SRStatus::decode_field_latency },
    msgp::FieldDecoder { name: "lt", bit: 0, decode: SRStatus::decode_field_xfer_rate_lrg },
    msgp::FieldDecoder { name: "st", bit: 0, decode: SRStatus::decode_field_xfer_rate_sml },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: SRStatus::decode_field_endpoint },
    msgp::FieldDecoder { name: "Secure", bit: 0, decode: SRStatus::decode_field_secure },
];

pub(super) const SITE_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<SiteResyncStatus>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: SiteResyncStatus::decode_field_version },
    msgp::FieldDecoder { name: "ss", bit: 0, decode: SiteResyncStatus::decode_field_status },
    msgp::FieldDecoder { name: "did", bit: 0, decode: SiteResyncStatus::decode_field_depl_id },
    msgp::FieldDecoder { name: "bkts", bit: 0, decode: SiteResyncStatus::decode_field_bucket_statuses },
    msgp::FieldDecoder { name: "tb", bit: 0, decode: SiteResyncStatus::decode_field_tot_buckets },
    msgp::FieldDecoder { name: "cst", bit: 0, decode: SiteResyncStatus::decode_field_target_replication_resync_status },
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
