//! PORT OF go-src/cmd/replication-trust.go (193 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::vendor::context::{self, Context};
use crate::vendor::net_http as http;
use crate::internal::bucket::replication as objectreplication;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::pkg::policy;

// type ( replicationTrustKey struct{}; replicaTrustKey struct{} )
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct replicationTrustKey {}
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub struct replicaTrustKey {}

// hasReplicationMarker reports whether the internal replication marker has
// its one accepted wire value. Header presence alone is never a trust signal.
pub fn hasReplicationMarker(h: &http::Header) -> bool {
    let values = h.get(&http::CanonicalHeaderKey(xhttp::MinIOSourceReplicationRequest));
    match values {
        Some(values) => values.len() == 1 && values[0] == "true",
        None => false,
    }
}

pub fn hasReplicationMarkerHeader(h: &http::Header) -> bool {
    h.get(&http::CanonicalHeaderKey(xhttp::MinIOSourceReplicationRequest)).is_some()
}

pub fn hasReplicaStatus(h: &http::Header) -> bool {
    h.Get(xhttp::AmzBucketReplicationStatus) == objectreplication::Replica.String()
}

pub fn withReplicationTrust(ctx: &Context, trusted: bool, replicaTrusted: bool) -> Context {
    let ctx = context::WithValue(ctx, replicationTrustKey {}, trusted);
    context::WithValue(&ctx, replicaTrustKey {}, trusted && replicaTrusted)
}

pub fn isTrustedReplication(ctx: &Context) -> bool {
    let trusted: bool = context::Value::<replicationTrustKey, bool>(ctx, replicationTrustKey {}).unwrap_or(false);
    trusted
}

pub fn isReplicaTrusted(ctx: &Context) -> bool {
    let trusted: bool = context::Value::<replicaTrustKey, bool>(ctx, replicaTrustKey {}).unwrap_or(false);
    trusted
}

// replicationPermissionAllowed must be called only after the request's
// existing authentication/signature path has succeeded and populated ReqInfo.
// Replication peers are authenticated principals; an anonymous bucket-policy
// grant must not turn client-controlled internal headers into trusted state.
pub async fn replicationPermissionAllowed(ctx: &Context, r: &http::Request, bucket: &str, object: &str, action: policy::Action) -> bool {
    let reqInfo = logger::GetReqInfo(ctx);
    let reqInfo = match reqInfo {
        None => return false,
        Some(ri) => ri,
    };
    if reqInfo.Cred.AccessKey == "" || !replicationHeadersSigned(r) {
        return false;
    }
    // TODO(port): ReqInfo is shared through Arc (Go *ReqInfo); fields are mutated in place.
    unsafe {
        let p = Arc::as_ptr(&reqInfo) as *mut logger::ReqInfo;
        (*p).BucketName = bucket.to_string();
        (*p).ObjectName = object.to_string();
    }
    authorizeRequest(ctx, r, action).await == ErrNone
}

// replicationHeadersSigned binds every internal control to the authenticated
// header signature. Query grants and SigV2 requests cannot confer peer trust.
// Call only after the request's signature has been verified.
pub fn replicationHeadersSigned(r: &http::Request) -> bool {
    if !isRequestSignatureV4(r) || isRequestPresignedSignatureV4(r) {
        return false;
    }
    let (sig, errCode) = parseSignV4(&r.Header.Get(xhttp::Authorization), &globalSite.read().Region(), serviceS3);
    if errCode != ErrNone {
        return false;
    }
    for name in replicationRequestHeaders.iter() {
        let present = r.Header.get(&http::CanonicalHeaderKey(name)).is_some();
        if present && !sig.SignedHeaders.contains(&name.to_lowercase()) {
            return false;
        }
    }
    true
}

// evaluateReplicationTrust decides whether a request may carry replication
// semantics for the given action. A request that declares itself a replica
// without holding the replication permission is rejected. trusted reports that
// the exact marker came from a permitted principal; replica additionally
// requires the request to declare REPLICA status.
pub async fn evaluateReplicationTrust(ctx: &Context, r: &http::Request, bucket: &str, object: &str, action: policy::Action) -> (bool, bool, APIErrorCode) {
    let rawReplica = hasReplicaStatus(&r.Header);
    let markerExact = hasReplicationMarker(&r.Header);
    let mut permitted = false;
    if rawReplica || markerExact {
        permitted = replicationPermissionAllowed(ctx, r, bucket, object, action).await;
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
pub static replicationRequestHeaders: Lazy<Vec<&'static str>> = Lazy::new(|| {
    vec![
        xhttp::MinIOSourceReplicationRequest,
        xhttp::MinIOSourceETag,
        xhttp::MinIOSourceMTime,
        xhttp::MinIOSourceDeleteMarker,
        xhttp::MinIOSourceDeleteMarkerDelete,
        xhttp::MinIOSourceTaggingTimestamp,
        xhttp::MinIOSourceObjectRetentionTimestamp,
        xhttp::MinIOSourceObjectLegalHoldTimestamp,
        "X-Minio-Replication-Server-Side-Encryption-Sealed-Key",
        "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm",
        "X-Minio-Replication-Server-Side-Encryption-Iv",
        "X-Minio-Replication-Encrypted-Multipart",
        xhttp::MinIOReplicationActualObjectSize,
        ReplicationSsecChecksumHeader,
        xhttp::AmzBucketReplicationStatus,
    ]
});

// ssecReplicaSealHeaders are the internal headers a source site attaches to a
// raw SSE-C replica write. Their presence means the body is source ciphertext
// that the destination can neither decrypt nor re-frame.
pub static ssecReplicaSealHeaders: Lazy<Vec<&'static str>> = Lazy::new(|| {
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
pub fn isRawSSECReplica(h: &http::Header, replicaTrusted: bool) -> bool {
    if !replicaTrusted {
        return false;
    }
    for name in ssecReplicaSealHeaders.iter() {
        if h.Get(name) != "" {
            return true;
        }
    }
    false
}

pub fn stripReplicationRequestHeaders(h: &mut http::Header) {
    for name in replicationRequestHeaders.iter() {
        h.Del(name);
    }
}

pub fn hasReplicationRequestHeaders(h: &http::Header) -> bool {
    for name in replicationRequestHeaders.iter() {
        if h.get(&http::CanonicalHeaderKey(name)).is_some() {
            return true;
        }
    }
    false
}

pub fn cloneRequestWithoutReplicationHeaders(ctx: &Context, r: &http::Request) -> http::Request {
    let mut clone = r.Clone(ctx);
    stripReplicationRequestHeaders(&mut clone.Header);
    // A streaming body reader built from the original request fills r.Trailer
    // as the body is consumed; the checksum reader must observe that same map.
    clone.Trailer = r.Trailer.clone();
    clone
}

// applyReplicationTrust binds the handler context to the effective request.
// The context marker is the authorization source of truth; header removal is
// defense in depth for option builders and future call sites.
pub fn applyReplicationTrust(ctx: &Context, r: &http::Request, trusted: bool, replicaTrusted: bool) -> (Context, http::Request) {
    let ctx = withReplicationTrust(ctx, trusted, replicaTrusted);
    if trusted {
        return (ctx.clone(), r.WithContext(ctx));
    }
    let clone = cloneRequestWithoutReplicationHeaders(&ctx, r);
    (ctx, clone)
}
