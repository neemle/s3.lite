
#![warn(unused_must_use)]

macro_rules! sentinel {
    ($e:expr_2021) => {
        anyhow::anyhow!("{}", $e)
    };
}

#[cfg(test)]
mod err_sr_tests;
#[cfg(test)]
mod sys_adapter_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod bucket_heal_tests;
#[cfg(test)]
mod peer_metrics_and_expiry_tests;
#[cfg(test)]
mod status_gap_tests;
#[cfg(test)]
mod pure_gap_tests;
#[cfg(test)]
mod expiry_gap_tests;
#[cfg(test)]
mod gap_batch_tests;
#[cfg(test)]
pub(crate) mod state_workflow_tests;
#[cfg(test)]
pub(crate) mod world_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod collector_tests;
#[cfg(test)]
mod heal_iam_tests;
#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod get_make_tests;
#[cfg(test)]
mod peer_service_tests;
#[cfg(test)]
mod peer_bucket_tests;
#[cfg(test)]
mod bucket_delete_tests;
#[cfg(test)]
mod edit_peer_tests;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod remove_tests;
#[cfg(test)]
mod heal_bucket_tests;
#[cfg(test)]
mod heal_config_tests;
#[cfg(test)]
mod heal_buckets_tests;
#[cfg(test)]
mod heal_refresh_tests;
#[cfg(test)]
mod heal_edges_tests;
#[cfg(test)]
mod heal_iam_edges_tests;
#[cfg(test)]
mod peer_edges_tests;
#[cfg(test)]
mod peer_make_edges_tests;
#[cfg(test)]
mod peer_service_edges_tests;
#[cfg(test)]
mod replicated_name_tests;
#[cfg(test)]
mod adapter_edges_tests;
#[cfg(test)]
mod state_edges_tests;
#[cfg(test)]
mod join_edges_tests;
#[cfg(test)]
mod peer_client_trust_tests;
#[cfg(test)]
mod edit_edges_tests;
#[cfg(test)]
mod repl_setup_edges_tests;
#[cfg(test)]
mod metadata_edges_tests;
#[cfg(test)]
mod status_edges_tests;
#[cfg(test)]
mod tail_edges_tests;
#[cfg(test)]
mod region_edges_tests;
#[cfg(test)]
mod resync_tests;

mod err_sr;
mod cors_replication;
mod replicated_expiry;
mod equal_site;
mod constants;
mod site_replication_sys;
mod site_replication_sys_load_object;
mod site_replication_sys_join_get;
mod site_replication_sys_get_make;
mod site_replication_sys_peer_make;
mod site_replication_sys_peer_service;
mod site_replication_sys_peer;
mod site_replication_sys_sync;
mod site_replication_sys_remove_unlink;
mod site_replication_sys_fetch_compute;
mod site_replication_sys_update_peer;
mod site_replication_sys_heal;
mod site_replication_sys_heal_buckets;
mod site_replication_sys_heal_iam;
mod site_replication_sys_get_heal;
mod site_replication_sys_peer_items;
mod bucket_delete;
mod bucket_delete_scope;
mod sr_state_data;
#[cfg(test)]
mod sr_state_data_tests;
#[cfg(test)]
mod built_in_policy_tests;
mod peer_site_info;
mod peer_join_plan;
mod peer_replication_setup;
mod cors_replication_state_kind;
mod cors_replication_state;
mod cors_update;
mod sr_config_error;
mod removal_plan;
mod unlink_plan;
mod sr_bucket_meta_info;
mod sr_policy;
mod sr_policy_mapping;
mod sr_user_info;
mod sr_group_desc;
mod sr_ilm_expiry_rule;
mod site_cells;
mod site_cell_tables;
mod bucket_config_source;
mod content_tally;
mod parsed_configs;
mod bucket_mismatches;
mod bucket_config_tally;
mod site_status_assembler;
mod site_status_assembler_add;
mod sr_iam_cache;
mod site_meta_info_collector;
mod site_meta_policy_maps;
mod bucket_lookup;
mod peer_change;
mod sr_bucket_stats_summary;
mod sr_policy_stats_summary;
mod sr_user_stats_summary;
mod sr_group_stats_summary;
mod sr_ilm_expiry_rule_stats_summary;
mod sr_status_info;
mod latest_peer_state;
mod latest_ilm_expiry_config;
mod bucket_presence;
mod bucket_heal;
mod heal_route;
mod latest_entity;
mod site_resync_run;
mod peer_replay;

pub use err_sr::{
    decode_peer_payload, err_eq, err_sr_backend_issue, err_sr_bucket_config_error,
    err_sr_bucket_meta_error, err_sr_config_missing_error, err_sr_peer_resp,
    err_sr_service_account, err_sriam_config_mismatch, err_sriam_error, error_matches,
    get_sr_state_file_path, iam_replication_result, new_cors_replication_state,
    new_sr_bucket_object_lock_meta, sr_object_lock_payload, xml_unmarshal,
};
pub use cors_replication::{
    apply_bucket_cors_metadata, are_cors_replication_states_equal,
    compare_cors_replication_states, cors_replication_state_from_info,
    decode_cors_replication_payload, equal_cors_replication_states, get_missing_site_names,
    get_priority_helper, get_s3_client, local_cors_updated_at, log_heal_failure,
    new_bucket_cors_replication_event, update_local_bucket_cors_metadata,
    validate_cors_replication_payload,
};
pub use replicated_expiry::{
    expiry_only_lifecycle, is_bkt_policy_replicated, is_bkt_quota_cfg_replicated,
    is_bkt_repl_cfg_replicated, is_group_desc_replicated, is_iam_policy_replicated,
    is_ilm_exp_rule_replicated, is_policy_mapping_replicated, is_replicated,
    is_user_info_replicated, parse_expiry_rule,
};
pub use equal_site::{
    check_bucket_create_not_stale, ilm_expiry_replication_enabled, install_site_replication,
    is_group_desc_equal, is_policy_mapping_equal, is_stale_bucket_create, is_user_info_equal,
    latest_cors_config, latest_entity, new_site_resync_status, site_replication_system,
};
pub use constants::{
    CONFIGURE_REPLICATION, CORS_REPLICATION_BASELINE, CORS_REPLICATION_LIVE,
    CORS_REPLICATION_TOMBSTONE, DELETE_BUCKET, ERR_SR_CANNOT_JOIN, ERR_SR_DUPLICATE_SITES,
    ERR_SR_OBJECT_LAYER_NOT_READY, ERR_SR_REQUESTOR_NOT_FOUND, ERR_SR_RESYNC_CANCELED,
    ERR_SR_RESYNC_STARTED, ERR_SR_RESYNC_TO_SELF, ERR_SR_SELF_NOT_FOUND,
    ERR_SR_STALE_BUCKET_CREATE, MAKE_BUCKET_WITH_VERSION, REPLICATE_BUCKET_METADATA,
    REPLICATE_IAM_ITEM, REPLICATION_STATUS_FIELD, SITE_REPLICATION_EDIT, SR_STATE_FILE,
    SR_STATE_FORMAT_VERSION1, SR_STATE_PREFIX,
};
pub use site_replication_sys::SiteReplicationSys;
pub use sr_state_data::SrStateData;
pub use peer_site_info::PeerSiteInfo;
pub use cors_replication_state_kind::CorsReplicationStateKind;
pub use cors_replication_state::CorsReplicationState;
pub use cors_update::CorsUpdate;
pub use sr_config_error::SrConfigError;
pub use sr_bucket_meta_info::SrBucketMetaInfo;
pub use sr_policy::SrPolicy;
pub use sr_policy_mapping::SrPolicyMapping;
pub use sr_user_info::SrUserInfo;
pub use sr_group_desc::SrGroupDesc;
pub use sr_ilm_expiry_rule::SrILMExpiryRule;
pub use sr_iam_cache::SrIAMCache;
pub use sr_bucket_stats_summary::SrBucketStatsSummary;
pub use sr_policy_stats_summary::SrPolicyStatsSummary;
pub use sr_user_stats_summary::SrUserStatsSummary;
pub use sr_group_stats_summary::SrGroupStatsSummary;
pub use sr_ilm_expiry_rule_stats_summary::SrILMExpiryRuleStatsSummary;
pub use sr_status_info::SrStatusInfo;
pub use latest_entity::LatestEntity;
pub use s3lite_ports::cmd::engine_vocab::MARK_DELETE;
pub use s3lite_ports::cmd::engine_vocab::NO_OP;
pub use s3lite_ports::cmd::engine_vocab::PURGE;
pub use s3lite_ports::cmd::engine_vocab::SRBucketDeleteOp;

#[cfg(test)]
use equal_site::{add_peer_metrics, most_recent_time};
#[cfg(test)]
use bucket_presence::BucketPresence;
#[cfg(test)]
use bucket_heal::BucketHeal;

s3lite_service_core::impl_hub_any!(SiteReplicationSys);
