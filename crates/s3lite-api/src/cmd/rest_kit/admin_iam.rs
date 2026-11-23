//! Helpers of the IAM administration handlers (users, groups, service accounts, access keys) on top of [`AdminCall`]: the
//! signed caller, policy arguments of the caller, the JSON request body, and the site replication hook.
use crate::cmd::admin_handlers_site_replication::json_body;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_services::cmd::{
    AuthPorts, BucketPolicyQueries, ErrorCodeMapExt, SiteReplicationHooks, SrDepsPorts,
    get_condition_values, repl_log_if, validate_admin_signature_with,
};
use s3lite_types::domain::types::typed_errors::IamError;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, ERR_ADMIN_CONFIG_BAD_JSON, ERR_ADMIN_CONFIG_TOO_LARGE, ERR_NONE,
    ERR_SERVER_NOT_INITIALIZED,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::admin::{AdminCall, AdminErr};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;
use s3lite_service_core::prelude::{Error, Result};
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

/// The user a credential acts for: its parent for derived credentials (service account, STS), else itself.
pub fn parent_or_self(cred: &auth::Credentials) -> &str {
    if cred.parent_user.is_empty() { &cred.access_key } else { &cred.parent_user }
}

impl AdminCall {
    /// A failed call as the reply of the handler.
    pub(crate) fn or_fail<T>(&self, res: Result<T>) -> std::result::Result<T, AdminErr> {
        res.map_err(|error| self.fail_err(&error))
    }

    /// The reply of an action the IAM does not allow.
    pub(crate) fn not_allowed(&self) -> AdminErr {
        self.fail_err(&Error::new(IamError::IAMActionNotAllowed))
    }

    /// The caller of a signed request (SigV4, no action checked yet) and whether it is the owner. For the handlers that decide
    /// the action by the request itself.
    pub(crate) async fn signed(&self) -> std::result::Result<(auth::Credentials, bool), AdminErr> {
        if self.app.infra.object_layer().is_none() || self.app.notify.notification_sys.is_none() {
            return Err(self.fail(ERR_SERVER_NOT_INITIALIZED));
        }
        let (cred, owner, s3_err) = validate_admin_signature_with(&self.auth_ctx(), &self.ctx, &self.head, "").await;
        if s3_err != ERR_NONE {
            return Err(self.fail(s3_err));
        }
        Ok((cred, owner))
    }

    /// The policy arguments of `action` for the caller of this request (with the condition values of the request).
    pub(crate) fn args(&self, cred: &auth::Credentials, owner: bool, action: impl Into<policy::Action>) -> policy::Args {
        policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: action.into(),
            condition_values: get_condition_values(&self.app.iam, &self.head, "", cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            ..Default::default()
        }
    }

    pub(crate) async fn is_allowed(&self, args: policy::Args) -> bool {
        self.app.iam.iam_sys.is_allowed(args).await
    }

    /// The request body, at most `limit` bytes: a declared length above that is refused as too large.
    pub(crate) async fn body_within(&mut self, limit: usize) -> std::result::Result<bytes::Bytes, AdminErr> {
        if self.request.content_length() > i64::try_from(limit).unwrap_or(i64::MAX) {
            return Err(self.fail(ERR_ADMIN_CONFIG_TOO_LARGE));
        }
        self.body(limit).await
    }

    /// The JSON request body, at most `limit` bytes: an unreadable one is refused as bad JSON.
    pub async fn json_body<T: serde::de::DeserializeOwned>(&mut self, limit: usize) -> std::result::Result<T, AdminErr> {
        let body = self.body_within(limit).await?;
        serde_json::from_slice(&body).map_err(|err| self.fail_api(ERROR_CODES.to_api_err_with_err(ERR_ADMIN_CONFIG_BAD_JSON, Some(&Error::from(err)))))
    }

    /// Tells the site replication of an IAM change (a failure is logged, not an error of the request).
    pub(crate) async fn iam_hook(&self, item: admin_types::SRIAMItem) {
        repl_log_if(&self.ctx, self.app.repl.site_replication_sys.iam_change_hook(item).await, &[]);
    }
}
