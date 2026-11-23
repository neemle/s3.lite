//! What a site does when a peer calls it (the server side of the site-to-site RPC): dispatch of the replicated IAM items,
//! bucket metadata and bucket operations to the site replication system, the IAM revision protocol, and the check of the
//! account a call is made as.
use anyhow::{Error, Result, anyhow};
use crate::cmd::app_state::AppState;
use crate::cmd::app_state::iam_hub::IamRevisionProtocol;
use crate::cmd::auth_types::ReqHead;
use crate::cmd::condition_values::get_condition_values;
use crate::cmd::lowered::AuthCtx;
use crate::cmd::site_replication_types::err_sr_invalid_request;
use s3lite_auth::auth;
use s3lite_bucket_types::bucket_meta_ports::BucketPolicyQueries;
use s3lite_ports::hubs::iam::RequestAuthorizer;
use s3lite_s3client::pkg::credentials;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::api_errors::ERR_NONE;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::pkg::policy;
use s3lite_ctx::Ctx;
use s3lite_sitepb::pb;

pub fn invalid_request() -> Error {
    err_sr_invalid_request(anyhow::Error::new(RequestError::InvalidArgument))
}

/// The secret key of the account `access_key` when the account is valid and its policy allows the admin action `action`
/// (what the admin API checks after the signature of a request); None otherwise.
pub async fn site_caller_secret(app: &'static AppState, access_key: &str, action: policy::AdminAction) -> Option<String> {
    let auth = AuthCtx::of(app);
    let head = ReqHead::new(&::http::Method::POST, &::http::Uri::from_static("/"), &::http::HeaderMap::new(), "", false);
    let (credentials, owner, error) = crate::cmd::check_key_valid(&auth, &Ctx::background(), "", access_key).await;
    if error != ERR_NONE {
        return None;
    }
    let allowed = auth
        .iam
        .iam_sys
        .is_allowed(policy::Args {
            account_name: credentials.access_key.clone(),
            groups: credentials.groups.clone(),
            action: policy::Action::from(action),
            condition_values: get_condition_values(auth.iam, &head, "", &credentials),
            is_owner: owner,
            claims: credentials.claims.clone(),
            ..Default::default()
        })
        .await;
    allowed.then_some(credentials.secret_key)
}

/// The IAM revision protocol of a peer's call: applies the batch (a JSON `iamRevisionBatch`, none for a status request) and
/// answers with the status of this site's IAM revisions and the failures of the items.
pub async fn peer_iam_revisions(app: &'static AppState, ctx: &Ctx, batch_json: &[u8]) -> Result<pb::IamRevisionsReply> {
    app.iam.iam_sys.peer_iam_revisions(app, ctx, batch_json).await
}


