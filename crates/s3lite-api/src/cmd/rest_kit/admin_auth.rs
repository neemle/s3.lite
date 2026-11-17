//! Authentication of the native handlers on the routes that do not need the object layer (registered with `nx!`).
use super::admin::{AdminCall, AdminErr};
use super::super::*;
use crate::internal::auth;
use crate::pkg::policy;

impl AdminCall {
    /// Authenticates the request (SigV4) for one action without asking for the object layer: the credentials of the caller
    /// when the action is allowed, the JSON error of the denial otherwise.
    pub async fn auth_cred(&self, action: policy::AdminAction) -> std::result::Result<auth::Credentials, AdminErr> {
        let (cred, err) = checkAdminRequestAuthWith(&self.auth_ctx(), &self.ctx, &mut self.shim(), action, "").await;
        if err == ErrNone { Ok(cred) } else { Err(self.fail(err)) }
    }
}
