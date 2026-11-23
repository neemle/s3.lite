#![warn(unused_must_use)]

mod constants;
mod sync_status;
mod ser_go;
mod peer_site;
mod bucket_bandwidth;
mod peer_info;
mod site_replication_info;
mod sr_add_options;
mod sr_edit_options;
mod sr_peer_join_req;
mod sr_remove_req;
mod sr_state_edit_req;
mod sr_state_info;
mod replicate_add_status;
mod replicate_remove_status;
mod replicate_edit_status;
mod sr_bucket_meta;
mod sr_bucket_info;
mod sr_policy_mapping;
mod sriam_policy;
mod sriam_user;
mod sr_group_info;
mod sr_session_policy;
mod sr_svc_acc_create;
mod sr_svc_acc_update;
mod sr_svc_acc_delete;
mod sr_svc_acc_change;
mod srsts_credential;
mod ilm_expiry_rule;
mod sriam_item;
mod sr_info;
mod sr_status_options;
mod sr_bucket_stats_summary;
mod sr_policy_stats_summary;
mod sr_user_stats_summary;
mod sr_group_stats_summary;
mod srilm_expiry_stats_summary;
mod sr_site_summary;
mod sr_status_info;
mod resync_bucket_status;
mod sr_resync_op_status;
mod r_stat;
mod timed_err_stats;
mod latency_stat;
mod xfer_stats;
mod worker_stat;
mod q_stat;
mod in_queue_metric;
mod repl_proxy_metric;
mod sr_metric;
mod sr_metrics_summary;
mod counter;
mod repl_mrf_stats;
mod downtime_stat;
mod downtime_info;
mod replicate_info;
mod proxy_metric;

pub use constants::{
    CONFIGURE_REPL_BKT_OP, DELETE_BUCKET_BKT_OP, FORCE_DELETE_BUCKET_BKT_OP,
    MAKE_WITH_VERSIONING_BKT_OP, PURGE_DELETED_BUCKET_OP, REPLICATE_ADD_STATUS_PARTIAL,
    REPLICATE_ADD_STATUS_SUCCESS, REPLICATE_REMOVE_STATUS_PARTIAL,
    REPLICATE_REMOVE_STATUS_SUCCESS, SITE_RESYNC_CANCEL, SITE_RESYNC_START, SRIAM_ITEM_GROUP_INFO,
    SRIAM_ITEM_IAM_USER, SRIAM_ITEM_POLICY, SRIAM_ITEM_POLICY_MAPPING, SRIAM_ITEM_STS_ACC,
    SRIAM_ITEM_SVC_ACC, SRILM_EXPIRY_RULE_ENTITY, SR_BUCKET_ENTITY, SR_BUCKET_META_LC_CONFIG,
    SR_BUCKET_META_TYPE_CORS_CONFIG, SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG,
    SR_BUCKET_META_TYPE_POLICY, SR_BUCKET_META_TYPE_QUOTA_CONFIG, SR_BUCKET_META_TYPE_SSE_CONFIG,
    SR_BUCKET_META_TYPE_TAGS, SR_BUCKET_META_TYPE_VERSION_CONFIG, SR_GROUP_ENTITY,
    SR_POLICY_ENTITY, SR_USER_ENTITY, SYNC_ENABLED,
};
pub use ser_go::get_sr_entity_type;
pub(crate) use ser_go::{ser_go_float, ser_go_float32};
pub use peer_site::PeerSite;
pub use bucket_bandwidth::BucketBandwidth;
pub use peer_info::PeerInfo;
pub use site_replication_info::SiteReplicationInfo;
pub use sr_add_options::SRAddOptions;
pub use sr_edit_options::SREditOptions;
pub use sr_peer_join_req::SRPeerJoinReq;
pub use sr_remove_req::SRRemoveReq;
pub use sr_state_edit_req::SRStateEditReq;
pub use sr_state_info::SRStateInfo;
pub use replicate_add_status::ReplicateAddStatus;
pub use replicate_remove_status::ReplicateRemoveStatus;
pub use replicate_edit_status::ReplicateEditStatus;
pub use sr_bucket_meta::SRBucketMeta;
pub use sr_bucket_info::SRBucketInfo;
pub use sr_policy_mapping::SRPolicyMapping;
pub use sriam_policy::SRIAMPolicy;
pub use sriam_user::SRIAMUser;
pub use sr_group_info::SRGroupInfo;
pub use sr_session_policy::SRSessionPolicy;
pub use sr_svc_acc_create::SRSvcAccCreate;
pub use sr_svc_acc_update::SRSvcAccUpdate;
pub use sr_svc_acc_delete::SRSvcAccDelete;
pub use sr_svc_acc_change::SRSvcAccChange;
pub use srsts_credential::SRSTSCredential;
pub use ilm_expiry_rule::ILMExpiryRule;
pub use sriam_item::SRIAMItem;
pub use sr_info::SRInfo;
pub use sr_status_options::SRStatusOptions;
pub use sr_bucket_stats_summary::SRBucketStatsSummary;
pub use sr_policy_stats_summary::SRPolicyStatsSummary;
pub use sr_user_stats_summary::SRUserStatsSummary;
pub use sr_group_stats_summary::SRGroupStatsSummary;
pub use srilm_expiry_stats_summary::SRILMExpiryStatsSummary;
pub use sr_site_summary::SRSiteSummary;
pub use sr_status_info::SRStatusInfo;
pub use resync_bucket_status::ResyncBucketStatus;
pub use sr_resync_op_status::SRResyncOpStatus;
pub use r_stat::RStat;
pub use timed_err_stats::TimedErrStats;
pub use latency_stat::LatencyStat;
pub use xfer_stats::XferStats;
pub use worker_stat::WorkerStat;
pub use q_stat::QStat;
pub use in_queue_metric::InQueueMetric;
pub use repl_proxy_metric::ReplProxyMetric;
pub use sr_metric::SRMetric;
pub use sr_metrics_summary::SRMetricsSummary;
pub use counter::Counter;
pub use repl_mrf_stats::ReplMRFStats;
pub use downtime_stat::DowntimeStat;
pub use downtime_info::DowntimeInfo;
pub use replicate_info::ReplicateInfo;
pub use proxy_metric::ProxyMetric;

use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// Enumerations (Go `type X string`)
// ---------------------------------------------------------------------------------------------

str_newtype!(
    /// SyncStatus - whether synchronous replication is enabled for a peer.
    SyncStatus
);

str_newtype!(
    /// BktOp represents the bucket operation being requested.
    BktOp
);

str_newtype!(
    /// SiteResyncOp is a type of operation that can be requested for site resync.
    SiteResyncOp
);

str_newtype!(
    /// SREntityType specifies type of entity in site replication
    SREntityType
);
