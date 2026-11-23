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

// UserIdentity represents a user's secret key and their status
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct UserIdentity {
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::go_json")]
    pub revoked_before: Timestamp,
    #[serde(rename = "expiresAt", default, with = "s3lite_time::go_json")]
    pub expires_at: Timestamp,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "credentials", default)]
    pub credentials: auth::Credentials,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::go_json")]
    pub updated_at: Timestamp,
}
