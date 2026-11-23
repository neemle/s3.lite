use crate::BktOp;
use crate::site_replication::part_01_site_repl_api_version::SREntityType;
use crate::SiteResyncOp;
use crate::SyncStatus;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

pub const SYNC_ENABLED: SyncStatus = SyncStatus::from_static("enable");

// BktOp values
pub const MAKE_WITH_VERSIONING_BKT_OP: BktOp = BktOp::from_static("make-with-versioning");

pub const CONFIGURE_REPL_BKT_OP: BktOp = BktOp::from_static("configure-replication");

pub const DELETE_BUCKET_BKT_OP: BktOp = BktOp::from_static("delete-bucket");

pub const FORCE_DELETE_BUCKET_BKT_OP: BktOp = BktOp::from_static("force-delete-bucket");

pub const PURGE_DELETED_BUCKET_OP: BktOp = BktOp::from_static("purge-deleted-bucket");

// Supported site resync operations
pub const SITE_RESYNC_START: SiteResyncOp = SiteResyncOp::from_static("start");

pub const SITE_RESYNC_CANCEL: SiteResyncOp = SiteResyncOp::from_static("cancel");

// Valid values for SREntityType
pub const SR_BUCKET_ENTITY: SREntityType = SREntityType::from_static("bucket");

pub const SR_POLICY_ENTITY: SREntityType = SREntityType::from_static("policy");

pub const SR_USER_ENTITY: SREntityType = SREntityType::from_static("user");

pub const SR_GROUP_ENTITY: SREntityType = SREntityType::from_static("group");

pub const SRILM_EXPIRY_RULE_ENTITY: SREntityType = SREntityType::from_static("ilm-expiry-rule");

// SRBucketMeta.Type values
pub const SR_BUCKET_META_TYPE_POLICY: &str = "policy";

pub const SR_BUCKET_META_TYPE_TAGS: &str = "tags";

pub const SR_BUCKET_META_TYPE_VERSION_CONFIG: &str = "version-config";

pub const SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG: &str = "object-lock-config";

pub const SR_BUCKET_META_TYPE_SSE_CONFIG: &str = "sse-config";

pub const SR_BUCKET_META_TYPE_QUOTA_CONFIG: &str = "quota-config";

pub const SR_BUCKET_META_TYPE_CORS_CONFIG: &str = "cors-config";

pub const SR_BUCKET_META_LC_CONFIG: &str = "lc-config";

// SRIAMItem.Type values
pub const SRIAM_ITEM_POLICY: &str = "policy";

pub const SRIAM_ITEM_POLICY_MAPPING: &str = "policy-mapping";

pub const SRIAM_ITEM_GROUP_INFO: &str = "group-info";

pub const SRIAM_ITEM_SVC_ACC: &str = "service-account";

pub const SRIAM_ITEM_STS_ACC: &str = "sts-account";

pub const SRIAM_ITEM_IAM_USER: &str = "iam-user";

// Replicate*Status values
pub const REPLICATE_ADD_STATUS_SUCCESS: &str = "Requested sites were configured for replication successfully.";

pub const REPLICATE_ADD_STATUS_PARTIAL: &str = "Some sites could not be configured for replication.";

pub const REPLICATE_REMOVE_STATUS_SUCCESS: &str = "Requested site(s) were removed from cluster replication successfully.";

pub const REPLICATE_REMOVE_STATUS_PARTIAL: &str = "Some site(s) could not be removed from cluster replication configuration.";
