use crate::cmd::*;
use crate::admin_types;
use crate::internal::auth;

/// A service account creation request, read and authorized: who asks, the options of the new account, the request and the
/// user the account is for.
pub(crate) struct ServiceAccountCall {
    pub cred: auth::Credentials,
    pub opts: NewServiceAccountOpts,
    pub create_req: admin_types::AddServiceAccountReq,
    pub target_user: String,
}
