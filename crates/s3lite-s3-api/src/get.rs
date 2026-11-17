//! GetObject, HeadObject and DeleteObject: conditional requests, ranges, the body stream and the header-bearing output.
use s3lite_types::reloc::api_errors::{ErrInvalidRange};
use crate::convert::{etag, needs_pipeline, non_empty, sys_meta, ts, ts_secs, user_metadata};
use crate::ctx::Cx;
use crate::errors::{from_code, status_only};
use bytes::{Bytes, BytesMut};
use futures::Stream;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_services::cmd::{delOpts, getOpts, app};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::cmd::{isErrObjectNotFound, isErrVersionNotFound, parseRequestRangeSpec};
use s3lite_types::cmd::{HTTPRangeSpec, HTTPRangeSpecMethods, ObjectInfo};
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::dto::{
    DeleteObjectInput, DeleteObjectOutput, ETagCondition, GetObjectInput, GetObjectOutput, HeadObjectInput,
    HeadObjectOutput, StreamingBlob, Timestamp,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

/// The conditional headers of a read.
#[derive(Clone, Default)]
struct Conditions {
    if_match: Option<ETagCondition>,
    if_none_match: Option<ETagCondition>,
    if_modified_since: Option<Timestamp>,
    if_unmodified_since: Option<Timestamp>,
}

impl Conditions {
    /// RFC 7232 order: If-Match, If-Unmodified-Since, If-None-Match, If-Modified-Since.
    fn evaluate(&self, oi: &ObjectInfo) -> Option<S3Error> {
        let stored = oi.ETag.trim_matches('"');
        let matches = |c: &ETagCondition| match c {
            ETagCondition::Any => true,
            ETagCondition::ETag(e) => e.value() == stored,
        };
        let modified = ts_secs(&oi.ModTime);
        let failed = || status_only("PreconditionFailed", http::StatusCode::PRECONDITION_FAILED);
        let not_modified = || status_only("NotModified", http::StatusCode::NOT_MODIFIED);
        match (&self.if_match, &self.if_unmodified_since) {
            (Some(m), _) if !matches(m) => return Some(failed()),
            (None, Some(t)) if modified > *t => return Some(failed()),
            _ => {}
        }
        match (&self.if_none_match, &self.if_modified_since) {
            (Some(m), _) if matches(m) => Some(not_modified()),
            (None, Some(t)) if modified <= *t => Some(not_modified()),
            _ => None,
        }
    }
}

pub(crate) async fn get_object(req: S3Request<GetObjectInput>) -> S3Result<S3Response<GetObjectOutput>> {
    let i = &req.input;
    let cx = Cx::of("GetObject", &req, &i.bucket, &i.key)?;
    let conds = Conditions {
        if_match: i.if_match.clone(),
        if_none_match: i.if_none_match.clone(),
        if_modified_since: i.if_modified_since.clone(),
        if_unmodified_since: i.if_unmodified_since.clone(),
    };
    let rs = range_of(&cx)?;
    let mut opts = getOpts(&app().buckets, &cx.ctx, &cx.shim, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    let verdict: Arc<Mutex<Option<S3Error>>> = Arc::new(Mutex::new(None));
    opts.CheckPrecondFn = Some(precondition_fn(conds, verdict.clone()));
    let request = ReadRequest { rs: rs.clone(), h: cx.shim.Header.clone() };
    let got = cx.objects.GetObjectNInfo(&cx.ctx, ObjectRef::new(&i.bucket, &i.key), request, opts).await;
    if let Some(e) = verdict.lock().unwrap().take() {
        return Err(e);
    }
    let gr = got.map_err(|e| cx.fail(&e))?;
    read_response(gr, rs)
}

/// The object layer calls this with the stored info before it opens the data; true stops the read.
fn precondition_fn(conds: Conditions, verdict: Arc<Mutex<Option<S3Error>>>) -> s3lite_ports::cmd::object_api_interface::CheckPreconditionFn {
    Arc::new(move |oi: ObjectInfo| -> futures::future::BoxFuture<'static, bool> {
        let (conds, verdict) = (conds.clone(), verdict.clone());
        Box::pin(async move {
            let failed = conds.evaluate(&oi);
            let stop = failed.is_some();
            *verdict.lock().unwrap() = failed;
            stop
        })
    })
}

fn range_of(cx: &Cx) -> S3Result<Option<HTTPRangeSpec>> {
    let header = cx.shim.Header.Get("Range");
    if header.is_empty() {
        return Ok(None);
    }
    match parseRequestRangeSpec(&header) {
        Ok(rs) => Ok(Some(rs)),
        Err(e) if s3lite_errkit::has(&e, &RequestError::InvalidRange) => Err(from_code(ErrInvalidRange)),
        Err(_) => Ok(None), // like S3: a malformed Range header is ignored
    }
}

fn read_response(mut gr: GetObjectReader, rs: Option<HTTPRangeSpec>) -> S3Result<S3Response<GetObjectOutput>> {
    let oi = gr.ObjInfo.clone();
    let (offset, length) = match span(&oi, &rs) {
        Ok(span) => span,
        Err(e) => {
            let _ = gr.Close(); // releases the lock the reader holds
            return Err(e);
        }
    };
    let mut out = GetObjectOutput {
        body: Some(StreamingBlob::wrap(PipeStream(pump(gr)))),
        content_length: Some(length),
        accept_ranges: Some("bytes".to_string()),
        ..Default::default()
    };
    fill_get(&mut out, &oi);
    if rs.is_some() {
        out.content_range = Some(format!("bytes {}-{}/{}", offset, offset + length - 1, oi.Size));
        return Ok(S3Response::with_status(out, http::StatusCode::PARTIAL_CONTENT));
    }
    Ok(S3Response::new(out))
}

/// Offset and length of the bytes to send; objects whose stored bytes need a decode stage are refused.
fn span(oi: &ObjectInfo, rs: &Option<HTTPRangeSpec>) -> S3Result<(i64, i64)> {
    if needs_pipeline(oi) {
        return Err(s3s::s3_error!(NotImplemented, "encrypted or compressed objects are not served by the s3s adapter yet"));
    }
    rs.GetOffsetLength(oi.Size).map_err(|_| from_code(ErrInvalidRange))
}

fn fill_get(out: &mut GetObjectOutput, oi: &ObjectInfo) {
    out.e_tag = etag(&oi.ETag);
    out.last_modified = Some(ts(&oi.ModTime));
    out.content_type = non_empty(&oi.ContentType);
    out.content_encoding = non_empty(&oi.ContentEncoding);
    out.cache_control = non_empty(&oi.CacheControl);
    out.content_disposition = sys_meta(&oi.UserDefined, "content-disposition");
    out.content_language = sys_meta(&oi.UserDefined, "content-language");
    out.metadata = user_metadata(&oi.UserDefined);
    out.version_id = non_empty(&oi.VersionID);
}

/// Reads the object on its own task (the reader is not `Sync`, the stream of s3s must be) and closes it at the end,
/// which releases the namespace lock the reader holds.
fn pump(mut gr: GetObjectReader) -> mpsc::Receiver<Result<Bytes, std::io::Error>> {
    let (tx, rx) = mpsc::channel(4);
    tokio::spawn(async move {
        loop {
            let mut buf = BytesMut::with_capacity(64 * 1024);
            match gr.read_buf(&mut buf).await {
                Ok(0) => break,
                Ok(_) => {
                    if tx.send(Ok(buf.freeze())).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
        let _ = gr.Close();
    });
    rx
}

struct PipeStream(mpsc::Receiver<Result<Bytes, std::io::Error>>);

impl Stream for PipeStream {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

pub(crate) async fn head_object(req: S3Request<HeadObjectInput>) -> S3Result<S3Response<HeadObjectOutput>> {
    let i = &req.input;
    let cx = Cx::of("HeadObject", &req, &i.bucket, &i.key)?;
    let opts = getOpts(&app().buckets, &cx.ctx, &cx.shim, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    let oi = cx.objects.GetObjectInfo(&cx.ctx, &i.bucket, &i.key, opts).await.map_err(|e| cx.fail(&e))?;
    let conds = Conditions {
        if_match: i.if_match.clone(),
        if_none_match: i.if_none_match.clone(),
        if_modified_since: i.if_modified_since.clone(),
        if_unmodified_since: i.if_unmodified_since.clone(),
    };
    if let Some(e) = conds.evaluate(&oi) {
        return Err(e);
    }
    let out = HeadObjectOutput {
        content_length: Some(oi.Size),
        accept_ranges: Some("bytes".to_string()),
        e_tag: etag(&oi.ETag),
        last_modified: Some(ts(&oi.ModTime)),
        content_type: non_empty(&oi.ContentType),
        content_encoding: non_empty(&oi.ContentEncoding),
        cache_control: non_empty(&oi.CacheControl),
        content_disposition: sys_meta(&oi.UserDefined, "content-disposition"),
        content_language: sys_meta(&oi.UserDefined, "content-language"),
        metadata: user_metadata(&oi.UserDefined),
        version_id: non_empty(&oi.VersionID),
        ..Default::default()
    };
    Ok(S3Response::new(out))
}

pub(crate) async fn delete_object(req: S3Request<DeleteObjectInput>) -> S3Result<S3Response<DeleteObjectOutput>> {
    let i = &req.input;
    let cx = Cx::of("DeleteObject", &req, &i.bucket, &i.key)?;
    let opts: ObjectOptions = delOpts(&app().buckets, &cx.ctx, &cx.shim, &i.bucket, &i.key).await.map_err(|e| cx.fail(&e))?;
    let oi = match cx.objects.DeleteObject(&cx.ctx, &i.bucket, &i.key, opts).await {
        Ok(oi) => oi,
        Err(e) if isErrObjectNotFound(&e) || isErrVersionNotFound(&e) => ObjectInfo::default(),
        Err(e) => return Err(cx.fail(&e)),
    };
    let out = DeleteObjectOutput {
        delete_marker: oi.DeleteMarker.then_some(true),
        version_id: non_empty(&oi.VersionID),
        ..Default::default()
    };
    Ok(S3Response::with_status(out, http::StatusCode::NO_CONTENT))
}
