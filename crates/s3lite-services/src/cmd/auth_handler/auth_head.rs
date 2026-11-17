//! The entry points of the admin, KMS and STS surfaces for a request given as plain data ([`ReqHead`]): the authentication
//! (the one SigV4 verifier, `sigv4_verify`) and the node proxy. Only the proxy turns the head into the shim request that the
//! old code still reads; when it stops reading it, it changes here and nowhere else.
use super::super::*;
use crate::prelude::*;
use super::super::sigv4_verify::{Payload, Scope, verify_header_v4};
use crate::internal::auth;
use crate::internal::logger;
use crate::pkg::policy;
use crate::vendor::net_http as nh;
use s3lite_ctx::Ctx;

/// The claims of the session token of the request (empty when it carries none or the token is not valid).
pub fn mustGetClaimsFromHeadWith(auth: &AuthCtx<'_>, head: &ReqHead) -> HashMap<String, serde_json::Value> {
    getClaimsFromTokenWith(auth, &head.session_token()).unwrap_or_default()
}

/// The caller of an STS request signed with SigV4 (AssumeRole): the signature is checked against the body that was read,
/// the caller must not be a temporary account or a service account, and the request must not bring a session token.
pub async fn signedSTSCaller(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, body: &Bytes) -> (auth::Credentials, APIErrorCode) {
    let region = auth.cfg.site.read().Region();
    let what = (Scope { service: "sts", region: &region }, Payload::Body(body));
    let (user, _, s3Err) = verify_header_v4(auth, ctx, head, what).await;
    if s3Err != ErrNone {
        return (auth::Credentials::default(), s3Err);
    }
    // Temporary credentials or service accounts cannot generate further temporary credentials, and session tokens are
    // not allowed in AssumeRole requests.
    if user.IsTemp() || user.IsServiceAccount() || !head.session_token().is_empty() {
        return (auth::Credentials::default(), ErrAccessDenied);
    }
    (user, ErrNone)
}

/// The caller of a request to the admin surfaces (admin REST, KMS, batch jobs): SigV4 in the header for the service `s3`,
/// over the payload hash the client declares. Anything else (presigned, SigV2, anonymous, JWT) is denied. The caller is
/// recorded in the request info of the context.
pub async fn validateAdminSignatureWith(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, region: &str) -> (auth::Credentials, bool, APIErrorCode) {
    let what = (Scope { service: "s3", region }, Payload::Declared);
    let (cred, owner, s3Err) = verify_header_v4(auth, ctx, head, what).await;
    if s3Err != ErrNone {
        return (cred, owner, s3Err);
    }
    if let Some(info) = logger::GetReqInfo(ctx) {
        info.set_cred(cred.clone());
        info.set_owner(owner);
        info.set_region(auth.cfg.site.read().Region());
    }
    (cred, owner, ErrNone)
}

/// The caller of an admin request when its signature is right and the IAM allows it the admin action.
pub async fn checkAdminRequestAuthWith(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, action: policy::AdminAction, region: &str) -> (auth::Credentials, APIErrorCode) {
    let (cred, owner, s3Err) = validateAdminSignatureWith(auth, ctx, head, region).await;
    if s3Err != ErrNone {
        return (cred, s3Err);
    }
    let args = policy::Args {
        AccountName: cred.AccessKey.clone(),
        Groups: cred.Groups.clone(),
        Action: policy::Action::from(action),
        ConditionValues: getConditionValues(auth.iam, head, "", &cred),
        IsOwner: owner,
        Claims: cred.Claims.clone(),
        ..Default::default()
    };
    let allowed = auth.iam.iam_sys.IsAllowed(args).await;
    (cred, if allowed { ErrNone } else { ErrAccessDenied })
}

/// A reply of another node, as the proxy collected it.
pub struct ProxiedReply {
    pub status: i32,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ProxiedReply {
    fn of(w: nh::BufferedResponseWriter) -> ProxiedReply {
        let headers = w.HeaderMap.iter().flat_map(|(name, values)| values.iter().map(|value| (name.clone(), value.clone()))).collect();
        ProxiedReply { status: w.Code, headers, body: w.Body }
    }
}

/// Sends the request, with its body, to the node a token points to (`token` carries the index of the node after the key
/// separator). Returns the token without the node index, and the reply of the other node when one was produced: its answer,
/// or with `return_err` the error of the failed proxying. None when the token points to this node (or to none).
pub async fn proxyHeadByToken(pc: &ProxyCtx<'_>, head: &ReqHead, body: &Bytes, token: &str, returnErr: bool) -> (String, Option<ProxiedReply>) {
    let mut r = head.to_shim(pc.ctx);
    r.ContentLength = i64::try_from(body.len()).unwrap_or(-1);
    r.Body = nh::Body::from_bytes(body.to_vec());
    let mut w = nh::BufferedResponseWriter::default();
    let (subToken, _, _) = proxyRequestByToken(pc, &mut w, &mut r, token, returnErr).await;
    (subToken, w.wroteHeader.then(|| ProxiedReply::of(w)))
}

/// Sends the request to the node with the index in the proxy endpoints (another node only). The reply of that node when the
/// proxying worked.
pub async fn proxyHeadByNodeIndex(pc: &ProxyCtx<'_>, head: &ReqHead, index: i32, returnErr: bool) -> Option<ProxiedReply> {
    let mut r = head.to_shim(pc.ctx);
    let mut w = nh::BufferedResponseWriter::default();
    let (proxied, success) = proxyRequestByNodeIndex(pc, &mut w, &mut r, index, returnErr).await;
    (proxied && success).then(|| ProxiedReply::of(w))
}
