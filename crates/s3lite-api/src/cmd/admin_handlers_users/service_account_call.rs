use crate::cmd::*;
use crate::prelude::*;
use crate::pkg::ldap as xldap;
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, ZipBuf, parent_or_self};
use crate::admin_types;
use crate::pkg::policy;
use s3lite_time::Timestamp;
use crate::internal::{auth, logger};
use s3lite_ctx::Ctx;
use crate::internal::config::dns;

/// A service account creation request, read and authorized: who asks, the options of the new account, the request and the
/// user the account is for.
pub(crate) struct ServiceAccountCall {
    pub cred: auth::Credentials,
    pub opts: NewServiceAccountOpts,
    pub create_req: admin_types::AddServiceAccountReq,
    pub target_user: String,
}
