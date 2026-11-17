//! The entry points of the old signature code and of the node proxy for a request given as plain data ([`ReqHead`]): the
//! admin, KMS and STS surfaces call these, and only these functions turn the head into the shim request that the old code
//! still reads. When the signature code and the proxy stop reading the shim request, they change here and nowhere else.
use super::super::*;
use crate::prelude::*;
use crate::internal::auth;
use crate::vendor::net_http as nh;
use s3lite_ctx::Ctx;

/// The claims of the session token of the request (empty when it carries none or the token is not valid).
pub fn mustGetClaimsFromHeadWith(auth: &AuthCtx<'_>, head: &ReqHead) -> HashMap<String, serde_json::Value> {
    getClaimsFromTokenWith(auth, &head.session_token()).unwrap_or_default()
}

/// The caller of an STS request signed with SigV4 (AssumeRole): the signature is checked against the body that was read,
/// the caller must not be a temporary account or a service account, and the request must not bring a session token.
pub async fn signedSTSCaller(auth: &AuthCtx<'_>, ctx: &Ctx, head: &ReqHead, body: &Bytes) -> (auth::Credentials, APIErrorCode) {
    let mut r = head.to_shim(ctx);
    r.Body = nh::Body::from_bytes(body.to_vec());
    if !isRequestSignatureV4(&r) {
        return (auth::Credentials::default(), ErrAccessDenied);
    }
    let region = auth.cfg.site.read().Region();
    let s3Err = isReqAuthenticatedWith(auth, ctx, &mut r, &region, serviceSTS).await;
    if s3Err != ErrNone {
        return (auth::Credentials::default(), s3Err);
    }
    let (user, _, s3Err) = getReqAccessKeyV4With(auth, &r, &region, serviceSTS).await;
    if s3Err != ErrNone {
        return (auth::Credentials::default(), s3Err);
    }
    // Temporary credentials or service accounts cannot generate further temporary credentials, and session tokens are
    // not allowed in AssumeRole requests.
    if user.IsTemp() || user.IsServiceAccount() || getSessionToken(&r) != "" {
        return (auth::Credentials::default(), ErrAccessDenied);
    }
    (user, ErrNone)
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
