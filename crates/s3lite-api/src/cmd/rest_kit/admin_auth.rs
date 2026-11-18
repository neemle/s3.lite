//! Authentication of the native handlers on the routes that do not need the object layer (registered with `nx!`).
use super::admin::{AdminCall, AdminErr};
use super::super::*;
use crate::internal::auth;
use crate::internal::logger;
use crate::pkg::policy;
use crate::prelude::*;

impl AdminCall {
    /// Authenticates the request (SigV4) for one action without asking for the object layer: the credentials of the caller
    /// when the action is allowed, the JSON error of the denial otherwise.
    pub(crate) async fn auth_cred(&self, action: policy::AdminAction) -> std::result::Result<auth::Credentials, AdminErr> {
        let (cred, err) = checkAdminRequestAuthWith(&self.auth_ctx(), &self.ctx, &self.head, action, "").await;
        if err == ErrNone { Ok(cred) } else { Err(self.fail(err)) }
    }
}

impl AdminCall {
    /// Authenticates the request (SigV4) and authorizes the S3 action on the bucket (the IAM check the S3 handlers made), then
    /// asks for the object layer: an unsigned or unauthorized call is answered before the readiness of the server shows.
    pub(crate) async fn auth_bucket(&self, action: policy::Action, bucket: &str) -> std::result::Result<Arc<dyn ObjectLayer>, AdminErr> {
        let (_, _, err) = validateAdminSignatureWith(&self.auth_ctx(), &self.ctx, &self.head, "").await;
        if err != ErrNone {
            return Err(self.fail(err));
        }
        if let Some(info) = logger::GetReqInfo(&self.ctx) {
            info.set_bucket_name(bucket.to_string());
        }
        let err = authorizeHeadWith(&self.auth_ctx(), &self.ctx, &self.head, action).await;
        if err != ErrNone {
            return Err(self.fail(err));
        }
        self.app.infra.object_layer().filter(|_| self.app.notify.notification_sys.is_some()).ok_or_else(|| self.fail(ErrServerNotInitialized))
    }
}
