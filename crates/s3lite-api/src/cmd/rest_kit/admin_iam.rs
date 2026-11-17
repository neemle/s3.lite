//! Helpers of the IAM administration handlers (users, groups, service accounts, access keys) on top of [`AdminCall`]: the
//! signed caller, policy arguments of the caller, replies sealed with the secret of the caller, and the site replication hook.
use super::super::*;
use super::admin::{AdminCall, AdminErr, AdminResult};
use crate::internal::auth;
use crate::madmin;
use crate::pkg::policy;
use crate::prelude::*;

/// The user a credential acts for: its parent for derived credentials (service account, STS), else itself.
pub fn parent_or_self(cred: &auth::Credentials) -> &str {
    if cred.ParentUser.is_empty() { &cred.AccessKey } else { &cred.ParentUser }
}

impl AdminCall {
    /// A failed call as the reply of the handler.
    pub fn or_fail<T>(&self, res: Result<T>) -> std::result::Result<T, AdminErr> {
        res.map_err(|err| self.fail_err(&err))
    }

    /// The reply of an action the IAM does not allow.
    pub fn not_allowed(&self) -> AdminErr {
        self.fail_err(&Error::new(IamError::IAMActionNotAllowed))
    }

    /// The caller of a signed request (SigV4, no action checked yet) and whether it is the owner. For the handlers that decide
    /// the action by the request itself.
    pub async fn signed(&self) -> std::result::Result<(auth::Credentials, bool), AdminErr> {
        if newObjectLayerFn().is_none() || self.app.notify.notification_sys.is_none() {
            return Err(self.fail(ErrServerNotInitialized));
        }
        let (cred, owner, s3Err) = validateAdminSignatureWith(&self.auth_ctx(), &self.ctx, &mut self.shim(), "").await;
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
            ConditionValues: getConditionValues(&self.app.iam, &self.shim(), "", cred),
            IsOwner: owner,
            Claims: cred.Claims.clone(),
            ..Default::default()
        }
    }

    pub async fn is_allowed(&self, args: policy::Args) -> bool {
        self.app.iam.iam_sys.IsAllowed(args).await
    }

    /// 200 with the JSON encoding of the value, encrypted with the secret key of the caller.
    pub fn ok_sealed<T: serde::Serialize>(&self, secret: &str, v: &T) -> AdminResult {
        let data = serde_json::to_vec(v).map_err(|err| self.fail_err(&Error::from(err)))?;
        self.ok_bytes(self.or_fail(madmin::EncryptData(secret, &data))?)
    }

    /// Tells the site replication of an IAM change (a failure is logged, not an error of the request).
    pub async fn iam_hook(&self, item: madmin::SRIAMItem) {
        replLogIf(&self.ctx, self.app.repl.site_replication_sys.IAMChangeHook(item).await, &[]);
    }
}
