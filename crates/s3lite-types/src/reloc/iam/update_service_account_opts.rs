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

/// What the update of a service account may change.
#[derive(Debug, Clone, Default)]
pub struct UpdateServiceAccountOpts {
    pub session_policy: Option<policy::Policy>,
    pub secret_key: String,
    pub status: String,
    pub name: String,
    pub description: String,
    pub expiration: Option<Timestamp>,
    // parentUser, when set, is the parent the caller was authorized for; an
    // account stored under another parent is refused as absent.
    pub parent_user: String,
}
