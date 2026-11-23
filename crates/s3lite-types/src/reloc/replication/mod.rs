//! Relocation step: see `reloc/mod.rs`.

#![warn(unused_must_use)]

mod msgp_gen;
mod timed;

mod constants;
mod target_replication;
mod replicate_target_decision;
mod replicate_decision;
mod resync_decision;
mod resync_target_decision;
mod replication_state;
mod version_purge_status_type;
mod rate_measurement_data;
mod rate_measurement;
mod running_stat;
mod running_stat_inner;
mod active_worker_stat;
mod q_stat;
mod in_queue_metric;
mod xfer_stats;
mod replication_mrf_stats;
mod sma;

pub use constants::{
    BETA, DEFAULT_WINDOW_SIZE, MIN_LARGE_OBJ_SIZE, OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP,
    OBJECT_LOCK_RETENTION_TIMESTAMP, REPLICATION_RESET, REPLICATION_SSEC_CHECKSUM_HEADER,
    REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS, REPLICA_TIMESTAMP,
    REPL_STATUS_REGEX, TAGGING_TIMESTAMP,
};
pub use target_replication::{
    calc_avg, equals, exponential_moving_average, get_composite_replication_status,
    get_composite_version_purge_status, new_rate_measurement, new_replicate_target_decision,
    new_sma, new_xfer_stats, replication_statuses_map, target_reset_header,
    version_purge_statuses_map,
};
pub use replicate_target_decision::ReplicateTargetDecision;
pub use replicate_decision::ReplicateDecision;
pub use resync_decision::ResyncDecision;
pub use resync_target_decision::ResyncTargetDecision;
pub use replication_state::ReplicationState;
pub use version_purge_status_type::VersionPurgeStatusType;
pub use rate_measurement_data::RateMeasurementData;
pub use rate_measurement::RateMeasurement;
pub use running_stat::RunningStat;
pub use active_worker_stat::ActiveWorkerStat;
pub use q_stat::QStat;
pub use in_queue_metric::InQueueMetric;
pub use xfer_stats::XferStats;
pub use replication_mrf_stats::ReplicationMRFStats;
pub use sma::SMA;
pub use crate::reloc::replication::timed::*;

use constants::{XFER_RATE_WINDOW};
use running_stat_inner::{RunningStatInner};
