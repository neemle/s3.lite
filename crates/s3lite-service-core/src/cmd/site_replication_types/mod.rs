//! The vocabulary of site replication that the rest of the core names (error constructors, state and statistics values,
//! the replicator service-account constant, the heal schedule) without depending on the site replication service, which is
//! the crate `s3lite-site-repl`.

#![warn(unused_must_use)]

mod sr_error;
mod replication_note;
mod sr_metrics_summary;
mod constants;
mod sr_peer_info;
mod heal_schedule;
mod sr_state;
mod sr_deps;
mod sr_stats;
mod site_replicator_cred;
mod site_resync_metrics;
mod bucket_sr;
mod sr_site;
mod sr_metric;
mod sr_state_v1;
mod sr_status;
mod site_resync_metrics_state;
mod resync_state;
mod site_resync_status;
mod site_resync_status_gen;
mod sr_metrics_gen;
mod self_action_fn;
mod peer_action_fn;
mod sr_stats_on_wire;

pub use sr_error::SRError;
pub use replication_note::ReplicationNote;
pub use sr_metrics_summary::SRMetricsSummary;
pub use constants::{
    ERR_SR_NOT_ENABLED, ERR_SR_NO_RESYNC, ERR_SR_PEER_NOT_FOUND, SITE_HEAL_TIME_INTERVAL,
    SITE_REPLICATOR_SVC_ACC, SITE_RESYNC_META_FORMAT, SITE_RESYNC_META_VERSION,
    SITE_RESYNC_META_VERSION_V1, SITE_RESYNC_PREFIX, SITE_RESYNC_SAVE_INTERVAL,
};
pub use sr_peer_info::SrPeerInfo;
pub use heal_schedule::HealSchedule;
pub use sr_state::SrState;
pub use sr_deps::SrDeps;
pub use sr_stats::SRStats;
pub use site_replicator_cred::SiteReplicatorCred;
pub use site_resync_metrics::SiteResyncMetrics;
pub use bucket_sr::{
    enable_peer_bucket_versioning, err_sr_invalid_request, get_sr_bucket_delete_op,
    load_site_resync_metadata, log_bucket_config_replication, merge_expiry_with_lc_config,
    new_sr_stats, rules_by_id, save_site_resync_metadata, site_resync_status, wrap_sr_err,
};
pub use sr_site::{
    get_site_client, get_sr_resync_file_path, new_site_resync_metrics, site_url_host, sr_cause,
    time_is_zero, xml_marshal,
};
pub use sr_metric::SRMetric;
pub use sr_state_v1::SrStateV1;
pub use sr_status::SRStatus;
pub use site_resync_metrics_state::SiteResyncMetricsState;
pub use resync_state::ResyncState;
pub use site_resync_status::SiteResyncStatus;
pub use self_action_fn::SelfActionFn;
pub use peer_action_fn::PeerActionFn;


#[cfg(test)]
mod gap_tests;
#[cfg(test)]
mod bucket_sr_tests;

#[cfg(test)]
mod site_resync_status_tests;
#[cfg(test)]
pub(in crate::cmd) mod site_topology_tests;
#[cfg(test)]
mod site_resync_workflow_tests;
#[cfg(test)]
mod site_netperf_paths_tests;
#[cfg(test)]
pub(in crate::cmd) mod target_health_tests;
