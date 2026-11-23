//! PORT OF go-src/cmd/replication-trust.go (193 lines)
#![warn(unused_must_use)]
use s3lite_ports::hubs::iam::auth;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_request_auth::authorize_request_with;
use s3lite_service_core::internal;
use s3lite_service_core::cmd::{AuthCtx, ObjRef, Type, cfg};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::pools_types::{is_replica_trusted, is_trusted_replication, with_replication_trust};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_ACCESS_DENIED, ERR_NONE};
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication as objectreplication;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::pkg::policy;

// hasReplicationMarker reports whether the internal replication marker has
// its one accepted wire value. Header presence alone is never a trust signal.
pub fn has_replication_marker(headers: &::http::HeaderMap) -> bool {
    let values = xhttp::hdr::values(headers, xhttp::SRV_SOURCE_REPLICATION_REQUEST);
    values.len() == 1 && values[0] == "true"
}

pub fn has_replication_marker_header(headers: &::http::HeaderMap) -> bool {
    headers.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST)
}

pub fn has_replica_status(headers: &::http::HeaderMap) -> bool {
    xhttp::hdr::get(headers, xhttp::AMZ_BUCKET_REPLICATION_STATUS) == objectreplication::REPLICA.string()
}

// replicationPermissionAllowed must be called only after the request's
// existing authentication/signature path has succeeded and populated ReqInfo.
// Replication peers are authenticated principals; an anonymous bucket-policy
// grant must not turn client-controlled internal headers into trusted state.
pub async fn replication_permission_allowed(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, target: ObjRef<'_>, action: policy::Action) -> bool {
    let req_info = logger::get_req_info(ctx);
    let Some(req_info) = req_info else { return false };
    if req_info.cred.read().access_key.is_empty() || !replication_headers_signed(request_head) {
        return false;
    }
    req_info.set_bucket_name(target.bucket.to_string());
    req_info.set_object_name(target.object.to_string());
    authorize_request_with(auth, ctx, request_head, action).await == ERR_NONE
}

// replicationHeadersSigned binds every internal control to the authenticated
// header signature. Query grants and SigV2 requests cannot confer peer trust.
// Call only after the request's signature has been verified.
pub fn replication_headers_signed(request_head: &ReqHead) -> bool {
    let Some(signed) = crate::signed_header_names(request_head) else {
        return false;
    };
    REPLICATION_REQUEST_HEADERS.iter().all(|name| !request_head.headers.contains_key(*name) || signed.contains(&name.to_lowercase()))
}

// evaluateReplicationTrust decides whether a request may carry replication
// semantics for the given action. A request that declares itself a replica
// without holding the replication permission is rejected. trusted reports that
// the exact marker came from a permitted principal; replica additionally
// requires the request to declare REPLICA status.
pub async fn evaluate_replication_trust(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead, target: ObjRef<'_>, action: policy::Action) -> (bool, bool, APIErrorCode) {
    let raw_replica = has_replica_status(&request_head.headers);
    let marker_exact = has_replication_marker(&request_head.headers);
    let mut permitted = false;
    if raw_replica || marker_exact {
        permitted = replication_permission_allowed(auth, ctx, request_head, target, action).await;
    }
    if raw_replica && !permitted {
        return (false, false, ERR_ACCESS_DENIED);
    }
    let trusted = marker_exact && permitted;
    (trusted, trusted && raw_replica, ERR_NONE)
}

// replicationRequestHeaders are internal request controls. They are removed
// only after signature verification when a request has not earned replication
// trust. Public S3/SSE/checksum headers, proxy loop guards, and replication
// validity/readiness probes are intentionally not listed here.
pub static REPLICATION_REQUEST_HEADERS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    vec![
        xhttp::SRV_SOURCE_REPLICATION_REQUEST,
        xhttp::SRV_SOURCE_E_TAG,
        xhttp::SRV_SOURCE_M_TIME,
        xhttp::SRV_SOURCE_DELETE_MARKER,
        xhttp::SRV_SOURCE_DELETE_MARKER_DELETE,
        xhttp::SRV_SOURCE_TAGGING_TIMESTAMP,
        xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP,
        xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP,
        "X-Minio-Replication-Server-Side-Encryption-Sealed-Key",
        "X-Minio-Replication-Server-Side-Encryption-Seal-Algorithm",
        "X-Minio-Replication-Server-Side-Encryption-Iv",
        "X-Minio-Replication-Encrypted-Multipart",
        xhttp::SRV_REPLICATION_ACTUAL_OBJECT_SIZE,
        REPLICATION_SSEC_CHECKSUM_HEADER,
        xhttp::AMZ_BUCKET_REPLICATION_STATUS,
    ]
});

// ssecReplicaSealHeaders are the internal headers a source site attaches to a
// raw SSE-C replica write. Their presence means the body is source ciphertext
// that the destination can neither decrypt nor re-frame.
pub static SSEC_REPLICA_SEAL_HEADERS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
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
pub fn is_raw_ssec_replica(headers: &::http::HeaderMap, replica_trusted: bool) -> bool {
    if !replica_trusted {
        return false;
    }
    for name in SSEC_REPLICA_SEAL_HEADERS.iter() {
        if !xhttp::hdr::get(headers, name).is_empty() {
            return true;
        }
    }
    false
}

pub fn strip_replication_request_headers(headers: &mut ::http::HeaderMap) {
    for name in REPLICATION_REQUEST_HEADERS.iter() {
        headers.remove(*name);
    }
}

pub fn has_replication_request_headers(headers: &::http::HeaderMap) -> bool {
    for name in REPLICATION_REQUEST_HEADERS.iter() {
        if headers.contains_key(*name) {
            return true;
        }
    }
    false
}

pub fn clone_request_without_replication_headers(request_head: &ReqHead) -> ReqHead {
    let mut clone = request_head.clone();
    strip_replication_request_headers(&mut clone.headers);
    clone
}

// applyReplicationTrust binds the handler context to the effective request.
// The context marker is the authorization source of truth; header removal is
// defense in depth for option builders and future call sites.
pub fn apply_replication_trust(ctx: &Ctx, request_head: &ReqHead, trusted: bool, replica_trusted: bool) -> (Ctx, ReqHead) {
    let ctx = with_replication_trust(ctx, trusted, replica_trusted);
    if trusted {
        return (ctx, request_head.clone());
    }
    let clone = clone_request_without_replication_headers(request_head);
    (ctx, clone)
}

#[cfg(test)]
#[path = "replication_trust_tests.rs"]
mod tests;
