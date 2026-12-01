//! The source of a server-side copy (CopyObject, UploadPartCopy): the `x-amz-copy-source` header, the authorization of the
//! source (existing tags, versioned actions), the copy-source preconditions and the opening of the source object.
use s3lite_services::cmd::ReqHead;
use crate::ctx::Cx;
use crate::errors::{from_api, from_code, from_err};
use crate::put_pre::{precondition_failed, Verdict};
use crate::write::Write;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::amztime;
use s3lite_kernel::domain::kernel::objnames::path2_bucket_object;
use s3lite_ports::cmd::object_api_interface::{CheckPreconditionFn, ObjectOptions};
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_services::cmd::{ AppState, AuthCtx,
    authorize_versioned_request_with_existing_tags, authorize_versioned_request_with_potential_tags,
    authorize_versioned_request_with_unread_tags, canonicalize_e_tag, trim_leading_slash, with_scoped_req_object, decrypt_object_info,
};
use s3lite_services::internal::http as xhttp;
use s3lite_services::pkg::policy;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, VersionNotFound};
use s3lite_types::reloc::api_errors::{APIError, APIErrorCode, ERR_INVALID_COPY_SOURCE, ERR_NONE};
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_urlkit as nu;
use s3s::{S3Error, S3Result};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

/// The object a copy reads: bucket, key and the version (empty: the latest).
#[derive(Clone)]
pub(crate) struct Source {
    pub bucket: String,
    pub object: String,
    pub version: String,
}

impl Source {
    /// The header is a percent-encoded `/bucket/key?versionId=...`; an empty bucket or key is an invalid source.
    pub(crate) fn parse(context: &Cx, header: &str, trim_slash: bool) -> S3Result<Source> {
        let (path, version) = match nu::parse_text(header) {
            Ok(url) => (url.path.clone(), url.query().get_value(xhttp::VERSION_ID).trim().to_string()),
            Err(_) => (header.to_string(), String::new()),
        };
        let (bucket, object) = path2_bucket_object(&path);
        if bucket.is_empty() || object.is_empty() {
            return Err(context.deny(ERR_INVALID_COPY_SOURCE));
        }
        let object = if trim_slash { trim_leading_slash(&object) } else { object };
        let src = Source { bucket, object, version };
        src.check_version(context)?;
        Ok(src)
    }

    /// A version id is `null` or a UUID; anything else names no version.
    fn check_version(&self, context: &Cx) -> S3Result<()> {
        let version = &self.version;
        if version.is_empty() || version == NULL_VERSION_ID || uuid::Uuid::parse_str(version).is_ok() {
            return Ok(());
        }
        let err = VersionNotFound { bucket: self.bucket.clone(), object: self.object.clone(), version_id: version.clone(), ..Default::default() };
        Err(context.fail(&anyhow::Error::new(err)))
    }

    /// GetObject on the source before it is read: the tags the policy may ask for are not known yet, so every candidate counts.
    pub(crate) async fn authorize_potential(&self, context: &Cx) -> S3Result<()> {
        let auth = context.auth();
        let code = with_scoped_req_object(&context.ctx, &self.bucket, &self.object, &self.version, || {
            authorize_versioned_request_with_potential_tags(&auth, &context.ctx, &context.head, (policy::GET_OBJECT_ACTION, &self.version))
        })
        .await;
        verdict(code)
    }

    /// GetObject on the source with the tags of the version that was read.
    pub(crate) async fn authorize_existing(&self, auth: &AuthCtx<'_>, (ctx, head): (&Ctx, &ReqHead), tags: &str) -> APIErrorCode {
        with_scoped_req_object(ctx, &self.bucket, &self.object, &self.version, || {
            authorize_versioned_request_with_existing_tags(auth, ctx, head, (policy::GET_OBJECT_ACTION, &self.version), tags)
        })
        .await
    }

    /// The same when the read itself failed: the caller sees AccessDenied unless the policy allows without the tags.
    async fn authorize_unread(&self, auth: &AuthCtx<'_>, (ctx, head): (&Ctx, &ReqHead), err: &anyhow::Error) -> APIErrorCode {
        with_scoped_req_object(ctx, &self.bucket, &self.object, &self.version, || {
            authorize_versioned_request_with_unread_tags(auth, ctx, head, (policy::GET_OBJECT_ACTION, &self.version), err)
        })
        .await
    }
}

pub(crate) fn verdict(code: APIErrorCode) -> S3Result<()> {
    if code == ERR_NONE { Ok(()) } else { Err(from_code(code)) }
}

/// The source object reader shared by the stages of the copy pipeline; whoever ends the copy closes it (idempotent), which
/// runs the cleanup of the object layer.
#[derive(Clone)]
pub(crate) struct SourceReader(Arc<Mutex<GetObjectReader>>);

impl SourceReader {
    pub(crate) fn new(reader: GetObjectReader) -> SourceReader {
        SourceReader(Arc::new(Mutex::new(reader)))
    }

    pub(crate) fn close(&self) {
        let _ = self.0.lock().unwrap().close();
    }
}

impl AsyncRead for SourceReader {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let mut inner = self.0.lock().unwrap();
        Pin::new(&mut *inner).poll_read(cx, buffer)
    }
}

/// Closes the source reader when the copy ends, whichever way it ends.
pub(crate) struct CloseOnDrop(pub SourceReader);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// How the source is read: the options of the read, the byte range (UploadPartCopy) and a range error that stops the copy
/// once the source is known to exist (a bad range is a precondition-like failure there).
pub(crate) struct ReadPlan {
    pub opts: ObjectOptions,
    pub range: Option<HTTPRangeSpec>,
    pub range_err: Option<APIError>,
}

/// The source as it was opened.
pub(crate) struct Opened {
    pub info: ObjectInfo,
    pub reader: SourceReader,
    pub _guard: CloseOnDrop,
}

/// What the precondition callback of the object layer sees: the callback only learns "stop", the reason is kept here.
#[derive(Clone)]
struct Seen {
    state: &'static AppState,
    ctx: Ctx,
    head: Arc<ReqHead>,
    src: Source,
    tags: Arc<Mutex<Option<String>>>,
    verdict: Verdict,
    range_err: Option<APIError>,
}

impl Seen {
    /// Tags authorization, decryption of the stored info, the copy-source preconditions, the range.
    async fn check(&self, mut oi: ObjectInfo) -> Option<S3Error> {
        *self.tags.lock().unwrap() = Some(oi.user_tags.clone());
        let code = self.src.authorize_existing(&AuthCtx::of(self.state), (&self.ctx, &self.head), &oi.user_tags).await;
        if code != ERR_NONE {
            return Some(from_code(code));
        }
        if let (_, Some(error)) = decrypt_object_info((self.state.host_ports(), &self.ctx), &mut oi, Some(&*self.head)).await {
            return Some(from_err(&self.ctx, &error));
        }
        precondition(&self.head, &oi).or_else(|| self.range_err.clone().map(from_api))
    }

    fn callback(&self) -> CheckPreconditionFn {
        let seen = self.clone();
        Arc::new(move |oi: ObjectInfo| {
            let seen = seen.clone();
            Box::pin(async move {
                let refused = seen.check(oi).await;
                let stop = refused.is_some();
                *seen.verdict.lock().unwrap() = refused;
                stop
            })
        })
    }
}

/// Opens the source for reading under `ctx` (the lock context of the copy) with the callback that authorizes the existing
/// tags and evaluates the copy-source preconditions against the stored object.
pub(crate) async fn open(writer: &Write, src: &Source, ctx: &Ctx, mut plan: ReadPlan) -> S3Result<Opened> {
    let seen = Seen {
        state: writer.state,
        ctx: writer.cx.ctx.clone(),
        head: Arc::new(writer.head.clone()),
        src: src.clone(),
        tags: Arc::default(),
        verdict: Verdict::default(),
        range_err: plan.range_err.take(),
    };
    plan.opts.check_precond_fn = Some(seen.callback());
    let request = ReadRequest { rs: plan.range, headers: writer.head.headers.clone() };
    let got = writer.cx.objects.get_object_n_info(ctx, ObjectRef::new(&src.bucket, &src.object), request, plan.opts).await;
    if let Some(refused) = seen.verdict.lock().unwrap().take() {
        return Err(refused);
    }
    match got {
        Ok(gr) => finish_open(&seen, gr).await,
        Err(error) => Err(read_failure(writer, &seen, &error).await),
    }
}

async fn finish_open(seen: &Seen, gr: GetObjectReader) -> S3Result<Opened> {
    let info = gr.obj_info.clone();
    let reader = SourceReader::new(gr);
    let guard = CloseOnDrop(reader.clone());
    if seen.tags.lock().unwrap().is_none() {
        verdict(seen.src.authorize_existing(&AuthCtx::of(seen.state), (&seen.ctx, &seen.head), &info.user_tags).await)?;
    }
    Ok(Opened { info, reader, _guard: guard })
}

/// A source that cannot be read: the caller who may not read it sees AccessDenied, not the reason.
async fn read_failure(writer: &Write, seen: &Seen, err: &anyhow::Error) -> S3Error {
    let stored = seen.tags.lock().unwrap().clone();
    let code = match stored {
        Some(tags) => seen.src.authorize_existing(&AuthCtx::of(seen.state), (&seen.ctx, &seen.head), &tags).await,
        None => seen.src.authorize_unread(&AuthCtx::of(seen.state), (&seen.ctx, &seen.head), err).await,
    };
    if code != ERR_NONE {
        return from_code(code);
    }
    writer.fail(err)
}

/// `x-amz-copy-source-if-*`: modified-since, unmodified-since, match and none-match, all answered with 412 (the object's
/// ETag and Last-Modified go with the refusal). A source without a modification time is not checked.
pub(crate) fn precondition(head: &ReqHead, oi: &ObjectInfo) -> Option<S3Error> {
    if oi.mod_time.is_zero() {
        return None;
    }
    let headers = &head.headers;
    let since = |name: &str| amztime::parse_header(&xhttp::hdr::get(headers, name)).ok();
    let if_match = xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE_IF_MATCH);
    let failed = since(xhttp::AMZ_COPY_SOURCE_IF_MODIFIED_SINCE).is_some_and(|time| !modified_since(&oi.mod_time, time))
        || (if_match.is_empty() && since(xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE).is_some_and(|time| modified_since(&oi.mod_time, time)))
        || etag_refused(&oi.e_tag, &if_match, &xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE_IF_NONE_MATCH));
    failed.then(|| precondition_failed(oi))
}

/// The header carries whole seconds, so the object counts as modified from the next full second on.
fn modified_since(modified: &Timestamp, given: Timestamp) -> bool {
    !modified.is_before(given + std::time::Duration::from_secs(1))
}

fn etag_refused(etag: &str, if_match: &str, if_none_match: &str) -> bool {
    let equal = |right: &str| right.trim() == "*" || canonicalize_e_tag(etag) == canonicalize_e_tag(right);
    (!if_match.is_empty() && !equal(if_match)) || (!if_none_match.is_empty() && equal(if_none_match))
}

#[cfg(test)]
mod tests;
