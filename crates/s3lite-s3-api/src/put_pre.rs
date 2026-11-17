//! The preconditions of a write, evaluated by the object layer under its lock against the stored object
//! (`checkPreconditionsPUT`): If-Match, If-None-Match and the replica "this version is already stored" check. The old
//! helper wrote the 412 itself; this one returns it as the verdict of the request.
use crate::errors::{from_code, from_err};
use crate::write::Write;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_services::cmd::{ConfigState, canonicalizeETag, isReplicaTrusted, olderThan, DecryptObjectInfo};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_services::vendor::net_http as nh;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::ErrPreconditionFailed;
use s3lite_types::reloc::replication::TaggingTimestamp;
use s3lite_types::reloc::reserved::ReservedMetadataPrefixLower;
use s3s::S3Error;
use std::sync::{Arc, Mutex};

/// Where the preconditions of the write leave their verdict (the object layer only learns "stop").
pub(crate) type Verdict = Arc<Mutex<Option<S3Error>>>;

/// How much of the decryption the check can skip.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The stored info is always decrypted (create/complete of a multipart upload).
    Decrypt,
    /// A raw SSE-C replica overwrite without a public precondition replaces the stored object whatever it holds: the
    /// stored info must not need to decrypt (a damaged replica left by an older bug is repaired by the retransmission).
    PutObject,
}

/// `None` lets the write go on; `Some` is the refusal to send.
pub(crate) async fn check(cfg: &'static ConfigState, ctx: &Ctx, shim: &nh::Request, mut oi: ObjectInfo, (opts, mode): (&ObjectOptions, Mode)) -> Option<S3Error> {
    let conditional = !shim.Header.Get(xhttp::IfMatch).is_empty() || !shim.Header.Get(xhttp::IfNoneMatch).is_empty();
    let ssec_replica = isReplicaTrusted(ctx) && crypto::SSEC.IsEncrypted(&opts.UserDefined);
    if (mode == Mode::Decrypt || !ssec_replica || conditional)
        && let (_, Some(err)) = DecryptObjectInfo(cfg, &mut oi, Some(shim)).await
    {
        return Some(from_err(ctx, &err));
    }
    refusal(ctx, shim, &oi, opts)
}

fn refusal(ctx: &Ctx, shim: &nh::Request, oi: &ObjectInfo, opts: &ObjectOptions) -> Option<S3Error> {
    // an object without a plausible modification time or a delete marker on top: proceed to upload
    if oi.ModTime.is_zero() || oi.ModTime.is_equal(Timestamp::from_secs_nanos(0, 0)) || oi.DeleteMarker {
        return None;
    }
    let if_match = shim.Header.Get(xhttp::IfMatch);
    let if_none_match = shim.Header.Get(xhttp::IfNoneMatch);
    let failed = (!if_match.is_empty() && !etag_equal(&oi.ETag, &if_match))
        || (!if_none_match.is_empty() && etag_equal(&oi.ETag, &if_none_match))
        || already_stored(ctx, oi, opts);
    failed.then(|| precondition_failed(oi))
}

/// The same version and ETag are stored already, so the (replicated) write is skipped; it is not for an SSE-C replica
/// (the key is not there to verify it) nor for a replica that carries newer tags.
fn already_stored(ctx: &Ctx, oi: &ObjectInfo, opts: &ObjectOptions) -> bool {
    let etag_match = !opts.PreserveETag.is_empty() && etag_equal(&oi.ETag, &opts.PreserveETag);
    let version_match = !opts.VersionID.is_empty() && opts.VersionID == oi.VersionID;
    let replica = isReplicaTrusted(ctx);
    let ssec_replica = replica && crypto::SSEC.IsEncrypted(&opts.UserDefined);
    let key = format!("{ReservedMetadataPrefixLower}{TaggingTimestamp}");
    let newer_tags = replica && olderThan(oi.UserDefined.get(&key).map(String::as_str).unwrap_or(""), opts.ReplicationSourceTaggingTimestamp);
    etag_match && version_match && !ssec_replica && !newer_tags
}

fn etag_equal(left: &str, right: &str) -> bool {
    right.trim() == "*" || canonicalizeETag(left) == canonicalizeETag(right)
}

/// 412 with the ETag and Last-Modified of the stored object.
pub(crate) fn precondition_failed(oi: &ObjectInfo) -> S3Error {
    let mut e = from_code(ErrPreconditionFailed);
    let mut headers = http::HeaderMap::new();
    if let Ok(v) = http::HeaderValue::from_str(&oi.ModTime.to_http_date()) {
        headers.insert(http::header::LAST_MODIFIED, v);
    }
    if !oi.ETag.is_empty()
        && let Ok(v) = http::HeaderValue::from_str(&format!("\"{}\"", oi.ETag))
    {
        headers.insert(http::header::ETAG, v);
    }
    e.set_headers(headers);
    e
}

/// Arms the object layer's precondition callback when the request (or a replica write) carries a condition.
pub(crate) fn install(w: &Write, opts: &mut ObjectOptions, mode: Mode) -> Verdict {
    let verdict = Verdict::default();
    let h = &w.shim.Header;
    opts.HasIfMatch = !h.Get(xhttp::IfMatch).is_empty();
    if !opts.PreserveETag.is_empty() || opts.HasIfMatch || !h.Get(xhttp::IfNoneMatch).is_empty() {
        opts.CheckPrecondFn = Some(callback(w, opts, mode, verdict.clone()));
    }
    verdict
}

fn callback(w: &Write, opts: &ObjectOptions, mode: Mode, verdict: Verdict) -> CheckPreconditionFn {
    let (shim, ctx, opts, cfg) = (Arc::new(w.shim.clone()), w.cx.ctx.clone(), opts.clone(), &w.state.cfg);
    Arc::new(move |oi: ObjectInfo| {
        let (shim, ctx, opts, verdict) = (shim.clone(), ctx.clone(), opts.clone(), verdict.clone());
        Box::pin(async move {
            let refused = check(cfg, &ctx, &shim, oi, (&opts, mode)).await;
            let stop = refused.is_some();
            *verdict.lock().unwrap() = refused;
            stop
        })
    })
}
