use crate::reloc::iam::path_policy::go_null_vec;
use crate::reloc::iam::go_time_map;
use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use const_format::concatcp;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// GroupInfo contains info about a group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct GroupInfo {
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub revoked_before: Timestamp,
    #[serde(rename = "memberGrants", default, skip_serializing_if = "HashMap::is_empty", with = "go_time_map")]
    pub member_grants: HashMap<String, Timestamp>,
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "status", default)]
    pub status: String,
    #[serde(rename = "members", default, deserialize_with = "go_null_vec")]
    pub members: Vec<String>,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}
