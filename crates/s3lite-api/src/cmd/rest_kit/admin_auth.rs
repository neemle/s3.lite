//! Authentication of the native handlers on the routes that do not need the object layer (registered with `nx!`).
use super::admin::{AdminCall, AdminErr};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{
    AuthPorts, SrDepsPorts, authorize_head_with, check_admin_request_auth_with,
    validate_admin_signature_with,
};
use s3lite_types::reloc::api_errors::{ERR_NONE, ERR_SERVER_NOT_INITIALIZED};
use base64::Engine as _;
use crate::internal::auth;
use crate::internal::logger;
use crate::pkg::policy;
use crate::prelude::*;

impl AdminCall {
    /// Authenticates the request (SigV4) for one action without asking for the object layer: the credentials of the caller
    /// when the action is allowed, the JSON error of the denial otherwise.
    pub(crate) async fn auth_cred(&self, action: policy::AdminAction) -> std::result::Result<auth::Credentials, AdminErr> {
        let (cred, error) = check_admin_request_auth_with(&self.auth_ctx(), &self.ctx, &self.head, action, "").await;
        if error == ERR_NONE { Ok(cred) } else { Err(self.fail(error)) }
    }
}

impl AdminCall {
    /// Authenticates the request (SigV4) and authorizes the S3 action on the bucket (the IAM check the S3 handlers made), then
    /// asks for the object layer: an unsigned or unauthorized call is answered before the readiness of the server shows.
    pub(crate) async fn auth_bucket(&self, action: policy::Action, bucket: &str) -> std::result::Result<Arc<dyn ObjectLayer>, AdminErr> {
        let (_, _, error) = validate_admin_signature_with(&self.auth_ctx(), &self.ctx, &self.head, "").await;
        if error != ERR_NONE {
            return Err(self.fail(error));
        }
        // The context of a handler call always carries the request info.
        logger::get_req_info(&self.ctx).iter().for_each(|info| info.set_bucket_name(bucket.to_string()));
        let error = authorize_head_with(&self.auth_ctx(), &self.ctx, &self.head, action).await;
        if error != ERR_NONE {
            return Err(self.fail(error));
        }
        self.app.infra.object_layer().filter(|_| self.app.notify.notification_sys.is_some()).ok_or_else(|| self.fail(ERR_SERVER_NOT_INITIALIZED))
    }
}
