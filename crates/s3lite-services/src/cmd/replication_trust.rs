//! PORT OF go-src/cmd/replication-trust.go (193 lines)
#![warn(unused_must_use)]
use super::*;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication as objectreplication;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::pkg::policy;

/// Context values: whether the request carries a trusted replication marker / comes from a trusted replica.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct replicationTrust(pub bool);
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct replicaTrust(pub bool);

// hasReplicationMarker reports whether the internal replication marker has
// its one accepted wire value. Header presence alone is never a trust signal.
pub fn hasReplicationMarker(h: &::http::HeaderMap) -> bool {
    let values = xhttp::hdr::values(h, xhttp::SrvSourceReplicationRequest);
    values.len() == 1 && values[0] == "true"
}

pub fn hasReplicationMarkerHeader(h: &::http::HeaderMap) -> bool {
    h.contains_key(xhttp::SrvSourceReplicationRequest)
}

pub fn hasReplicaStatus(h: &::http::HeaderMap) -> bool {
    xhttp::hdr::get(h, xhttp::AmzBucketReplicationStatus) == objectreplication::Replica.String()
}

pub(crate) fn withReplicationTrust(ctx: &Ctx, trusted: bool, replicaTrusted: bool) -> Ctx {
    let ctx = ctx.with_value(replicationTrust(trusted));
    ctx.with_value(replicaTrust(trusted && replicaTrusted))
}

pub fn isTrustedReplication(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<replicationTrust>().is_some_and(|v| v.0);
    trusted
}

pub fn isReplicaTrusted(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<replicaTrust>().is_some_and(|v| v.0);
    trusted
}

// replicationPermissionAllowed must be called only after the request's
// existing authentication/signature path has succeeded and populated ReqInfo.
// Replication peers are authenticated principals; an anonymous bucket-policy
// grant must not turn client-controlled internal headers into trusted state.
pub async fn replicationPermissionAllowed(auth: &AuthCtx<'_>, ctx: &Ctx, r: &ReqHead, target: ObjRef<'_>, action: policy::Action) -> bool {
    let reqInfo = logger::GetReqInfo(ctx);
    let Some(reqInfo) = reqInfo else { return false };
    if reqInfo.Cred.read().AccessKey.is_empty() || !replicationHeadersSigned(r) {
        return false;
    }
    reqInfo.set_bucket_name(target.bucket.to_string());
    reqInfo.set_object_name(target.object.to_string());
    authorizeRequestWith(auth, ctx, r, action).await == ErrNone
}

// replicationHeadersSigned binds every internal control to the authenticated
// header signature. Query grants and SigV2 requests cannot confer peer trust.
// Call only after the request's signature has been verified.
pub(crate) fn replicationHeadersSigned(r: &ReqHead) -> bool {
    let Some(signed) = sigv4_verify::signed_header_names(r) else {
        return false;
    };
    replicationRequestHeaders.iter().all(|name| !r.headers.contains_key(*name) || signed.contains(&name.to_lowercase()))
}

// evaluateReplicationTrust decides whether a request may carry replication
// semantics for the given action. A request that declares itself a replica
// without holding the replication permission is rejected. trusted reports that
// the exact marker came from a permitted principal; replica additionally
// requires the request to declare REPLICA status.
pub async fn evaluateReplicationTrust(auth: &AuthCtx<'_>, ctx: &Ctx, r: &ReqHead, target: ObjRef<'_>, action: policy::Action) -> (bool, bool, APIErrorCode) {
    let rawReplica = hasReplicaStatus(&r.headers);
    let markerExact = hasReplicationMarker(&r.headers);
    let mut permitted = false;
    if rawReplica || markerExact {
        permitted = replicationPermissionAllowed(auth, ctx, r, target, action).await;
    }
    if rawReplica && !permitted {
        return (false, false, ErrAccessDenied);
    }
    let trusted = markerExact && permitted;
    (trusted, trusted && rawReplica, ErrNone)
}

// replicationRequestHeaders are internal request controls. They are removed
// only after signature verification when a request has not earned replication
// trust. Public S3/SSE/checksum headers, proxy loop guards, and replication
// validity/readiness probes are intentionally not listed here.
pub(crate) static replicationRequestHeaders: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    vec![
        xhttp::SrvSourceReplicationRequest,
        xhttp::SrvSourceETag,
        xhttp::SrvSourceMTime,
        xhttp::SrvSourceDeleteMarker,
        xhttp::SrvSourceDeleteMarkerDelete,
        xhttp::SrvSourceTaggingTimestamp,
        xhttp::SrvSourceObjectRetentionTimestamp,
        xhttp::SrvSourceObjectLegalHoldTimestamp,
        "X-Minio-Replication-Server-Side-Encryption-Sealed-Key",
        "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm",
        "X-Minio-Replication-Server-Side-Encryption-Iv",
        "X-Minio-Replication-Encrypted-Multipart",
        xhttp::SrvReplicationActualObjectSize,
        ReplicationSsecChecksumHeader,
        xhttp::AmzBucketReplicationStatus,
    ]
});

// ssecReplicaSealHeaders are the internal headers a source site attaches to a
// raw SSE-C replica write. Their presence means the body is source ciphertext
// that the destination can neither decrypt nor re-frame.
pub(crate) static ssecReplicaSealHeaders: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    vec![
        "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm",
        "X-Minio-Replication-Server-Side-Encryption-Sealed-Key",
        "X-Minio-Replication-Server-Side-Encryption-Iv",
    ]
});

// isRawSSECReplica reports whether a request is a replica write carrying a
// source SSE-C seal. replicaTrusted must be the value evaluateReplicationTrust
// returned for this request: the headers alone are client controlled and are
// never a trust signal on their own.
pub fn isRawSSECReplica(h: &::http::HeaderMap, replicaTrusted: bool) -> bool {
    if !replicaTrusted {
        return false;
    }
    for name in ssecReplicaSealHeaders.iter() {
        if !xhttp::hdr::get(h, name).is_empty() {
            return true;
        }
    }
    false
}

pub(crate) fn stripReplicationRequestHeaders(h: &mut ::http::HeaderMap) {
    for name in replicationRequestHeaders.iter() {
        h.remove(*name);
    }
}

pub fn hasReplicationRequestHeaders(h: &::http::HeaderMap) -> bool {
    for name in replicationRequestHeaders.iter() {
        if h.contains_key(*name) {
            return true;
        }
    }
    false
}

pub(crate) fn cloneRequestWithoutReplicationHeaders(r: &ReqHead) -> ReqHead {
    let mut clone = r.clone();
    stripReplicationRequestHeaders(&mut clone.headers);
    clone
}

// applyReplicationTrust binds the handler context to the effective request.
// The context marker is the authorization source of truth; header removal is
// defense in depth for option builders and future call sites.
pub fn applyReplicationTrust(ctx: &Ctx, r: &ReqHead, trusted: bool, replicaTrusted: bool) -> (Ctx, ReqHead) {
    let ctx = withReplicationTrust(ctx, trusted, replicaTrusted);
    if trusted {
        return (ctx, r.clone());
    }
    let clone = cloneRequestWithoutReplicationHeaders(r);
    (ctx, clone)
}
