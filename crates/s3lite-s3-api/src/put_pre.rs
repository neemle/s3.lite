//! The preconditions of a write, evaluated by the object layer under its lock against the stored object
//! (`checkPreconditionsPUT`): If-Match, If-None-Match and the replica "this version is already stored" check. The old
//! helper wrote the 412 itself; this one returns it as the verdict of the request.
use s3lite_services::cmd::ReqHead;
use crate::errors::{from_code, from_err};
use crate::write::Write;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_services::cmd::{ConfigState, canonicalize_e_tag, is_replica_trusted, older_than, decrypt_object_info};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::ERR_PRECONDITION_FAILED;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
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
pub(crate) async fn check(cfg: &'static ConfigState, ctx: &Ctx, head: &ReqHead, mut oi: ObjectInfo, (opts, mode): (&ObjectOptions, Mode)) -> Option<S3Error> {
    let conditional = !head.value(xhttp::IF_MATCH).is_empty() || !head.value(xhttp::IF_NONE_MATCH).is_empty();
    let ssec_replica = is_replica_trusted(ctx) && crypto::SSEC.is_encrypted(&opts.user_defined);
    if (mode == Mode::Decrypt || !ssec_replica || conditional)
        && let (_, Some(err)) = decrypt_object_info((cfg, ctx), &mut oi, Some(head)).await
    {
        return Some(from_err(ctx, &err));
    }
    refusal(ctx, head, &oi, opts)
}

fn refusal(ctx: &Ctx, head: &ReqHead, oi: &ObjectInfo, opts: &ObjectOptions) -> Option<S3Error> {
    // an object without a plausible modification time or a delete marker on top: proceed to upload
    if oi.mod_time.is_zero() || oi.mod_time.is_equal(Timestamp::from_secs_nanos(0, 0)) || oi.delete_marker {
        return None;
    }
    let if_match = head.value(xhttp::IF_MATCH);
    let if_none_match = head.value(xhttp::IF_NONE_MATCH);
    let failed = (!if_match.is_empty() && !etag_equal(&oi.e_tag, &if_match))
        || (!if_none_match.is_empty() && etag_equal(&oi.e_tag, &if_none_match))
        || already_stored(ctx, oi, opts);
    failed.then(|| precondition_failed(oi))
}

/// The same version and ETag are stored already, so the (replicated) write is skipped; it is not for an SSE-C replica
/// (the key is not there to verify it) nor for a replica that carries newer tags.
fn already_stored(ctx: &Ctx, oi: &ObjectInfo, opts: &ObjectOptions) -> bool {
    let etag_match = !opts.preserve_e_tag.is_empty() && etag_equal(&oi.e_tag, &opts.preserve_e_tag);
    let version_match = !opts.version_id.is_empty() && opts.version_id == oi.version_id;
    let replica = is_replica_trusted(ctx);
    let ssec_replica = replica && crypto::SSEC.is_encrypted(&opts.user_defined);
    let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let newer_tags = replica && older_than(oi.user_defined.get(&key).map(String::as_str).unwrap_or(""), opts.replication_source_tagging_timestamp);
    etag_match && version_match && !ssec_replica && !newer_tags
}

fn etag_equal(left: &str, right: &str) -> bool {
    right.trim() == "*" || canonicalize_e_tag(left) == canonicalize_e_tag(right)
}

/// 412 with the ETag and Last-Modified of the stored object.
pub(crate) fn precondition_failed(oi: &ObjectInfo) -> S3Error {
    let mut e = from_code(ERR_PRECONDITION_FAILED);
    let mut headers = http::HeaderMap::new();
    if let Ok(v) = http::HeaderValue::from_str(&oi.mod_time.to_http_date()) {
        headers.insert(http::header::LAST_MODIFIED, v);
    }
    if !oi.e_tag.is_empty()
        && let Ok(v) = http::HeaderValue::from_str(&format!("\"{}\"", oi.e_tag))
    {
        headers.insert(http::header::ETAG, v);
    }
    e.set_headers(headers);
    e
}

/// Arms the object layer's precondition callback when the request (or a replica write) carries a condition.
pub(crate) fn install(w: &Write, opts: &mut ObjectOptions, mode: Mode) -> Verdict {
    let verdict = Verdict::default();
    let h = &w.head.headers;
    opts.has_if_match = !xhttp::hdr::get(h, xhttp::IF_MATCH).is_empty();
    if !opts.preserve_e_tag.is_empty() || opts.has_if_match || !xhttp::hdr::get(h, xhttp::IF_NONE_MATCH).is_empty() {
        opts.check_precond_fn = Some(callback(w, opts, mode, verdict.clone()));
    }
    verdict
}

fn callback(w: &Write, opts: &ObjectOptions, mode: Mode, verdict: Verdict) -> CheckPreconditionFn {
    let (head, ctx, opts, cfg) = (Arc::new(w.head.clone()), w.cx.ctx.clone(), opts.clone(), &w.state.cfg);
    Arc::new(move |oi: ObjectInfo| {
        let (head, ctx, opts, verdict) = (head.clone(), ctx.clone(), opts.clone(), verdict.clone());
        Box::pin(async move {
            let refused = check(cfg, &ctx, &head, oi, (&opts, mode)).await;
            let stop = refused.is_some();
            *verdict.lock().unwrap() = refused;
            stop
        })
    })
}
