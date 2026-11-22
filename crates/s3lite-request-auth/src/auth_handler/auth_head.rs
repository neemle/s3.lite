//! The entry points of the admin, KMS and STS surfaces for a request given as plain data ([`ReqHead`]): the authentication
//! (the one SigV4 verifier, `sigv4_verify`) and the node proxy.
use s3lite_types::reloc::api_errors::APIErrorCode;
use s3lite_service_core::cmd::AuthCtx;
use bytes::Bytes;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3lite_types::reloc::api_errors::ERR_NONE;
use std::collections::HashMap;
use s3lite_api_vocabulary::ProxiedReply;
use s3lite_api_vocabulary::ProxyCtx;
use s3lite_service_core::cmd::ReqHead;
use crate::get_claims_from_token_with;
use s3lite_service_core::cmd::get_condition_values;
use s3lite_api_vocabulary::proxy_request_by_node_index;
use s3lite_api_vocabulary::proxy_request_by_token;
use crate::sigv4_verify::{Payload, Scope, verify_header_v4};
use s3lite_auth::auth;
use crate::internal::logger;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;

/// The claims of the session token of the request (empty when it carries none or the token is not valid).
pub fn must_get_claims_from_head_with(auth: &AuthCtx<'_>, head: &ReqHead) -> HashMap<String, serde_json::Value> {
    get_claims_from_token_with(auth, &head.session_token()).unwrap_or_default()
}

/// The caller of an STS request signed with SigV4 (AssumeRole): the signature is checked against the body that was read,
/// the caller must not be a temporary account or a service account, and the request must not bring a session token.
pub async fn signed_sts_caller(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, body: &Bytes) -> (auth::Credentials, APIErrorCode) {
    let region = auth.cfg.site.read().region();
    let what = (Scope { service: "sts", region: &region }, Payload::Body(body));
    let (user, _, s3_err) = verify_header_v4(auth, ctx, head, what).await;
    if s3_err != ERR_NONE {
        return (auth::Credentials::default(), s3_err);
    }
    // Temporary credentials or service accounts cannot generate further temporary credentials, and session tokens are
    // not allowed in AssumeRole requests.
    if user.is_temp() || user.is_service_account() || !head.session_token().is_empty() {
        return (auth::Credentials::default(), ERR_ACCESS_DENIED);
    }
    (user, ERR_NONE)
}

/// The caller of a request to the admin surfaces (admin REST, KMS, batch jobs): SigV4 in the header for the service `s3`,
/// over the payload hash the client declares. Anything else (presigned, SigV2, anonymous, JWT) is denied. The caller is
/// recorded in the request info of the context.
pub async fn validate_admin_signature_with(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, region: &str) -> (auth::Credentials, bool, APIErrorCode) {
    let what = (Scope { service: "s3", region }, Payload::Declared);
    let (cred, owner, s3_err) = verify_header_v4(auth, ctx, head, what).await;
    if s3_err != ERR_NONE {
        return (cred, owner, s3_err);
    }
    let info = logger::request_info(ctx);
    info.set_cred(cred.clone());
    info.set_owner(owner);
    info.set_region(auth.cfg.site.read().region());
    (cred, owner, ERR_NONE)
}

/// The caller of an admin request when its signature is right and the IAM allows it the admin action.
pub async fn check_admin_request_auth_with(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, action: policy::AdminAction, region: &str) -> (auth::Credentials, APIErrorCode) {
    let (cred, owner, s3_err) = validate_admin_signature_with(auth, ctx, head, region).await;
    if s3_err != ERR_NONE {
        return (cred, s3_err);
    }
    let args = policy::Args {
        account_name: cred.access_key.clone(),
        groups: cred.groups.clone(),
        action: policy::Action::from(action),
        condition_values: get_condition_values(auth.iam, head, "", &cred),
        is_owner: owner,
        claims: cred.claims.clone(),
        ..Default::default()
    };
    let allowed = auth.iam.iam_sys.is_allowed(args).await;
    (cred, if allowed { ERR_NONE } else { ERR_ACCESS_DENIED })
}

/// Sends the request, with its body, to the node a token points to (`token` carries the index of the node after the key
/// separator). Returns the token without the node index, and the reply of the other node when one was produced: its answer,
/// or with `return_err` the error of the failed proxying. None when the token points to this node (or to none).
pub async fn proxy_head_by_token(pc: &ProxyCtx<'_>, head: &ReqHead, body: &Bytes, token: &str, return_err: bool) -> (String, Option<ProxiedReply>) {
    let (sub_token, proxied) = proxy_request_by_token(pc, (head, body), token, return_err).await;
    (sub_token, proxied.reply)
}

/// Sends the request to the node with the index in the proxy endpoints (another node only). The reply of that node when the
/// proxying worked.
pub async fn proxy_head_by_node_index(pc: &ProxyCtx<'_>, head: &ReqHead, index: i32, return_err: bool) -> Option<ProxiedReply> {
    let proxied = proxy_request_by_node_index(pc, (head, &Bytes::new()), index, return_err).await;
    proxied.reply.filter(|_| proxied.proxied && proxied.success)
}
