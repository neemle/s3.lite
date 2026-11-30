//! The preconditions of a write, evaluated by the object layer under its lock against the stored object
//! (`checkPreconditionsPUT`): If-Match, If-None-Match and the replica "this version is already stored" check. The old
//! helper wrote the 412 itself; this one returns it as the verdict of the request.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::ReqHead;
use crate::errors::{from_code, from_err};
use crate::write::Write;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_services::cmd::{canonicalize_e_tag, is_replica_trusted, older_than, decrypt_object_info};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::logger;
use s3lite_services::internal::{crypto, http as xhttp};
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
pub(crate) async fn check(config: HostPorts<'static>, ctx: &Ctx, head: &ReqHead, mut oi: ObjectInfo, (options, mode): (&ObjectOptions, Mode)) -> Option<S3Error> {
    let conditional = !head.value(xhttp::IF_MATCH).is_empty() || !head.value(xhttp::IF_NONE_MATCH).is_empty();
    let ssec_replica = is_replica_trusted(ctx) && crypto::SSEC.is_encrypted(&options.user_defined);
    if (mode == Mode::Decrypt || !ssec_replica || conditional)
        && let (_, Some(error)) = decrypt_object_info((config, ctx), &mut oi, Some(head)).await
    {
        return Some(from_err(ctx, &error));
    }
    refusal(ctx, head, &oi, options).map(|mut error| {
        error.set_request_id(logger::request_info(ctx).request_id.clone());
        error
    })
}

fn refusal(ctx: &Ctx, head: &ReqHead, oi: &ObjectInfo, options: &ObjectOptions) -> Option<S3Error> {
    // an object that is not there or a delete marker on top: proceed to upload
    if oi.mod_time.is_zero() || oi.delete_marker {
        return None;
    }
    let if_match = head.value(xhttp::IF_MATCH);
    let if_none_match = head.value(xhttp::IF_NONE_MATCH);
    let failed = (!if_match.is_empty() && !etag_equal(&oi.e_tag, &if_match))
        || (!if_none_match.is_empty() && etag_equal(&oi.e_tag, &if_none_match))
        || already_stored(ctx, oi, options);
    failed.then(|| precondition_failed(oi))
}

/// The same version and ETag are stored already, so the (replicated) write is skipped; it is not for an SSE-C replica
/// (the key is not there to verify it) nor for a replica that carries newer tags.
fn already_stored(ctx: &Ctx, oi: &ObjectInfo, options: &ObjectOptions) -> bool {
    let etag_match = !options.preserve_e_tag.is_empty() && etag_equal(&oi.e_tag, &options.preserve_e_tag);
    let version_match = !options.version_id.is_empty() && options.version_id == oi.version_id;
    let replica = is_replica_trusted(ctx);
    let ssec_replica = replica && crypto::SSEC.is_encrypted(&options.user_defined);
    let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let newer_tags = replica && older_than(oi.user_defined.get(&key).map(String::as_str).unwrap_or(""), options.replication_source_tagging_timestamp);
    etag_match && version_match && !ssec_replica && !newer_tags
}

fn etag_equal(left: &str, right: &str) -> bool {
    right.trim() == "*" || canonicalize_e_tag(left) == canonicalize_e_tag(right)
}

/// 412 with the ETag and Last-Modified of the stored object.
pub(crate) fn precondition_failed(oi: &ObjectInfo) -> S3Error {
    let mut error = from_code(ERR_PRECONDITION_FAILED);
    let mut headers = http::HeaderMap::new();
    http::HeaderValue::from_str(&oi.mod_time.to_http_date()).into_iter().for_each(|header_value| {
        headers.insert(http::header::LAST_MODIFIED, header_value);
    });
    Some(&oi.e_tag).filter(|tag| !tag.is_empty()).and_then(|tag| http::HeaderValue::from_str(&format!("\"{tag}\"")).ok()).into_iter().for_each(|header_value| {
        headers.insert(http::header::ETAG, header_value);
    });
    error.set_headers(headers);
    error
}

/// Arms the object layer's precondition callback when the request (or a replica write) carries a condition.
pub(crate) fn install(writer: &Write, options: &mut ObjectOptions, mode: Mode) -> Verdict {
    let verdict = Verdict::default();
    let headers = &writer.head.headers;
    options.has_if_match = !xhttp::hdr::get(headers, xhttp::IF_MATCH).is_empty();
    if !options.preserve_e_tag.is_empty() || options.has_if_match || !xhttp::hdr::get(headers, xhttp::IF_NONE_MATCH).is_empty() {
        options.check_precond_fn = Some(callback(writer, options, mode, verdict.clone()));
    }
    verdict
}

fn callback(writer: &Write, options: &ObjectOptions, mode: Mode, verdict: Verdict) -> CheckPreconditionFn {
    let (head, ctx, options, config) = (Arc::new(writer.head.clone()), writer.cx.ctx.clone(), options.clone(), writer.state.host_ports());
    Arc::new(move |oi: ObjectInfo| {
        let (head, ctx, options, verdict) = (head.clone(), ctx.clone(), options.clone(), verdict.clone());
        Box::pin(async move {
            let refused = check(config, &ctx, &head, oi, (&options, mode)).await;
            let stop = refused.is_some();
            *verdict.lock().unwrap() = refused;
            stop
        })
    })
}

#[cfg(test)]
mod tests;
