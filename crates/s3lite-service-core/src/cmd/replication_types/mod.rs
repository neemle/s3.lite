//! The vocabulary of bucket replication that the rest of the core names (target client and health values, resync status
//! values, replication statistics values, the worker pool options, the replication config lookup, the multipart upload
//! helpers of the batch replicate job) without depending on the replication service, which is the crate
//! `s3lite-replication`.

#![warn(unused_must_use)]
#![allow(unused_imports, reason = "a pull-back target: it keeps the broad name environment of the stems its items were cut from")]

mod target_client;
mod ep_health;
mod latency_stat;
mod repl_proxy_api;
mod replicated_target_info;
mod repl_stat;
mod resync_opts;
mod resync_status_type;
mod target_replication_resync_status;
mod constants;
mod case_insensitive_map;
mod upload_target;
mod multipart_replication;
mod put_replication;
#[cfg(test)]
mod replica_metadata_tests;
mod replication_action;
mod replica_put_options;
mod part_reader;
mod gr_async_read;
mod object_retention_getter;
mod validate_replication_destination_options;

pub use target_client::TargetClient;
pub use ep_health::EpHealth;
pub use latency_stat::LatencyStat;
pub use repl_proxy_api::ReplProxyAPI;
pub use replicated_target_info::ReplicatedTargetInfo;
pub use repl_stat::ReplStat;
pub use resync_opts::ResyncOpts;
pub use resync_status_type::ResyncStatusType;
pub use target_replication_resync_status::TargetReplicationResyncStatus;
pub use constants::{
    NO_RESYNC, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED,
    STANDARD_HEADERS,
};
pub use case_insensitive_map::CaseInsensitiveMap;
pub use upload_target::UploadTarget;
pub use multipart_replication::MultipartReplication;
pub use put_replication::{
    clone_err, current_replication_stats, get_crc_meta, get_replication_config,
    is_standard_header, put_replication_opts, replication_tagging_timestamp,
    validate_replication_destination,
};
pub use replication_action::ReplicationAction;
pub use part_reader::PartReader;
pub use gr_async_read::GrAsyncRead;
pub use object_retention_getter::ObjectRetentionGetter;
pub use validate_replication_destination_options::ValidateReplicationDestinationOptions;
pub use crate::admin_types::ProxyMetric;

use constants::{TARGET_REPLICATION_RESYNC_STATUS_FIELDS, UPLOAD_ATTEMPTS};
use put_replication::{retry_pause};
use replica_put_options::{ReplicaPutOptions};

#[cfg(test)]
mod gap_tests;

#[cfg(test)]
mod target_replication_resync_status_tests;
