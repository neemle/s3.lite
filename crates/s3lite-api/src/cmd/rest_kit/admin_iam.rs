//! Helpers of the IAM administration handlers (users, groups, service accounts, access keys) on top of [`AdminCall`]: the
//! signed caller, policy arguments of the caller, the JSON request body, and the site replication hook.
use super::super::*;
use super::admin::{AdminCall, AdminErr};
use crate::internal::auth;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;

/// The user a credential acts for: its parent for derived credentials (service account, STS), else itself.
pub fn parent_or_self(cred: &auth::Credentials) -> &str {
    if cred.ParentUser.is_empty() { &cred.AccessKey } else { &cred.ParentUser }
}

impl AdminCall {
    /// A failed call as the reply of the handler.
    pub(crate) fn or_fail<T>(&self, res: Result<T>) -> std::result::Result<T, AdminErr> {
        res.map_err(|err| self.fail_err(&err))
    }

    /// The reply of an action the IAM does not allow.
    pub(crate) fn not_allowed(&self) -> AdminErr {
        self.fail_err(&Error::new(IamError::IAMActionNotAllowed))
    }

    /// The caller of a signed request (SigV4, no action checked yet) and whether it is the owner. For the handlers that decide
    /// the action by the request itself.
    pub async fn signed(&self) -> std::result::Result<(auth::Credentials, bool), AdminErr> {
        if self.app.infra.object_layer().is_none() || self.app.notify.notification_sys.is_none() {
            return Err(self.fail(ErrServerNotInitialized));
        }
        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth_ctx(), &self.ctx, &self.head, "").await;
        if s3Err != ErrNone {
            return Err(self.fail(s3Err));
        }
        Ok((cred, owner))
    }

    /// The policy arguments of `action` for the caller of this request (with the condition values of the request).
    pub fn args(&self, cred: &auth::Credentials, owner: bool, action: impl Into<policy::Action>) -> policy::Args {
        policy::Args {
            AccountName: cred.AccessKey.clone(),
            Groups: cred.Groups.clone(),
            Action: action.into(),
            ConditionValues: getConditionValues(&self.app.iam, &self.head, "", cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            ..Default::default()
        }
    }

    pub(crate) async fn is_allowed(&self, args: policy::Args) -> bool {
        self.app.iam.iam_sys.IsAllowed(args).await
    }

    /// The request body, at most `limit` bytes: a declared length above that is refused as too large.
    pub(crate) async fn body_within(&mut self, limit: usize) -> std::result::Result<bytes::Bytes, AdminErr> {
        if self.r.content_length() > i64::try_from(limit).unwrap_or(i64::MAX) {
            return Err(self.fail(ErrAdminConfigTooLarge));
        }
        self.body(limit).await
    }

    /// The JSON request body, at most `limit` bytes: an unreadable one is refused as bad JSON.
    pub async fn json_body<T: serde::de::DeserializeOwned>(&mut self, limit: usize) -> std::result::Result<T, AdminErr> {
        let body = self.body_within(limit).await?;
        serde_json::from_slice(&body).map_err(|err| self.fail_api(errorCodes.ToAPIErrWithErr(ErrAdminConfigBadJSON, Some(&Error::from(err)))))
    }

    /// Tells the site replication of an IAM change (a failure is logged, not an error of the request).
    pub(crate) async fn iam_hook(&self, item: admin_types::SRIAMItem) {
        replLogIf(&self.ctx, self.app.repl.site_replication_sys.IAMChangeHook(item).await, &[]);
    }
}
