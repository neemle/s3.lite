//! PutObject and UploadPart: the body stream of s3s becomes the hash reader of the object layer (size, MD5, SHA-256 and the
//! client checksum are verified while the object layer reads it).
use s3lite_types::reloc::api_errors::{ErrEntityTooLarge, ErrInvalidChecksum, ErrInvalidDigest, ErrInvalidPart, ErrMissingContentLength};
use crate::convert::{etag, non_empty};
use crate::ctx::Cx;
use crate::errors::from_code;
use futures::{StreamExt, TryStreamExt};
use s3lite_services::cmd::{getContentSha256Cksum, isMaxObjectSize, putOptsFromReq, serviceS3, skipContentSha256Cksum};
use s3lite_services::cmd::{app, extractMetadataFromReq, ObjRef};
use s3lite_services::internal::{etag as etagpkg, hash};
use s3lite_services::vendor::net_http as nh;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, PartRef, UploadRef};
use s3lite_types::reloc::readers::NewPutObjReader;
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob, UploadPartInput, UploadPartOutput};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::sync::{Arc, Mutex};

pub(crate) async fn put_object(mut req: S3Request<PutObjectInput>) -> S3Result<S3Response<PutObjectOutput>> {
    let (bucket, key) = (req.input.bucket.clone(), req.input.key.clone());
    let cx = Cx::of("PutObject", &req, &bucket, &key)?;
    let size = checked_size(req.input.content_length)?;
    let mut shim = cx.shim.clone();
    let metadata = extractMetadataFromReq(&cx.ctx, &mut shim).map_err(|e| cx.fail(&e))?;
    let mut opts = putOptsFromReq(&app().buckets, &cx.ctx, &shim, ObjRef { bucket: &bucket, object: &key }, Some(metadata.clone())).await.map_err(|e| cx.fail(&e))?;
    opts.UserDefined.extend(metadata);
    let trailers = trailer_slot(&mut shim);
    let reader = hash_reader(&cx, &shim, body_reader(req.input.body.take(), req.trailing_headers.clone(), trailers), size)?;
    opts.WantChecksum = reader.Checksum();
    let data = NewPutObjReader(Arc::new(reader));
    let oi = cx.objects.PutObject(&cx.ctx, ObjectRef::new(&bucket, &key), data, opts).await.map_err(|e| cx.fail(&e))?;
    let out = PutObjectOutput { e_tag: etag(&oi.ETag), version_id: non_empty(&oi.VersionID), ..Default::default() };
    Ok(S3Response::new(out))
}

pub(crate) async fn upload_part(mut req: S3Request<UploadPartInput>) -> S3Result<S3Response<UploadPartOutput>> {
    let (bucket, key) = (req.input.bucket.clone(), req.input.key.clone());
    let (upload_id, part_id) = (req.input.upload_id.clone(), req.input.part_number);
    let cx = Cx::of("UploadPart", &req, &bucket, &key)?;
    if !(1..=10000).contains(&part_id) {
        return Err(from_code(ErrInvalidPart));
    }
    let size = checked_size(req.input.content_length)?;
    let upload = UploadRef::new(&bucket, &key, &upload_id);
    let mi = cx.objects.GetMultipartInfo(&cx.ctx, upload, ObjectOptions::default()).await.map_err(|e| cx.fail(&e))?;
    let opts = part_opts(&cx, &bucket, &key, &mi.UserDefined).await?;
    let mut shim = cx.shim.clone();
    let trailers = trailer_slot(&mut shim);
    let body = body_reader(req.input.body.take(), req.trailing_headers.clone(), trailers);
    let reader = hash_reader(&cx, &shim, body, size)?;
    let data = NewPutObjReader(Arc::new(reader));
    let part = PartRef { upload, partID: part_id };
    let pi = cx.objects.PutObjectPart(&cx.ctx, part, data, opts).await.map_err(|e| cx.fail(&e))?;
    Ok(S3Response::new(UploadPartOutput { e_tag: etag(&pi.ETag), ..Default::default() }))
}

async fn part_opts(
    cx: &Cx,
    bucket: &str,
    key: &str,
    upload_meta: &std::collections::HashMap<String, String>,
) -> S3Result<ObjectOptions> {
    if upload_meta.keys().any(|k| k.to_ascii_lowercase().starts_with("x-minio-internal-server-side-encryption")) {
        return Err(s3s::s3_error!(NotImplemented, "encrypted uploads are not served by the s3s adapter yet"));
    }
    putOptsFromReq(&app().buckets, &cx.ctx, &cx.shim, ObjRef { bucket, object: key }, Some(upload_meta.clone())).await.map_err(|e| cx.fail(&e))
}

fn checked_size(content_length: Option<i64>) -> S3Result<i64> {
    let size = content_length.ok_or_else(|| from_code(ErrMissingContentLength))?;
    if size < 0 {
        return Err(from_code(ErrMissingContentLength));
    }
    if isMaxObjectSize(size) {
        return Err(from_code(ErrEntityTooLarge));
    }
    Ok(size)
}

fn hash_reader(cx: &Cx, shim: &nh::Request, body: Box<dyn hash::AnyReader>, size: i64) -> S3Result<hash::Reader> {
    let md5 = etagpkg::FromContentMD5(&shim.Header).map_err(|_| from_code(ErrInvalidDigest))?.String();
    let sha256 = payload_sha256(shim);
    let opts = hash::Options { MD5Hex: md5, SHA256Hex: sha256, Size: size, ActualSize: size, ..Default::default() };
    let reader = hash::NewReaderWithOpts(&cx.ctx, body, opts).map_err(|e| cx.fail(&e))?;
    reader.AddChecksum(shim, false).map_err(|_| from_code(ErrInvalidChecksum))?;
    Ok(reader)
}

/// The SHA-256 the client declared for the payload; none for streaming and unsigned payloads (s3s verifies the chunk
/// signatures itself).
fn payload_sha256(shim: &nh::Request) -> String {
    let declared = shim.Header.Get("X-Amz-Content-Sha256");
    if declared.starts_with("STREAMING-") || skipContentSha256Cksum(shim) {
        return String::new();
    }
    getContentSha256Cksum(shim, serviceS3)
}

/// The trailer header map the hash reader reads the trailing checksum from once the body is consumed.
type TrailerSlot = Arc<Mutex<nh::Header>>;

fn trailer_slot(shim: &mut nh::Request) -> TrailerSlot {
    let slot: TrailerSlot = Arc::new(Mutex::new(nh::Header::new()));
    shim.Trailer = Some(slot.clone());
    slot
}

/// The s3s body (a stream of chunks, already de-chunked and signature-checked for aws-chunked uploads) as the blocking
/// reader the hash reader consumes. s3s hands the trailing headers of an aws-chunked upload to the implementation and does
/// not verify the checksum in them: at the end of the stream they are copied into the slot the hash reader verifies.
fn body_reader(body: Option<StreamingBlob>, trailing: Option<TrailingHeaders>, slot: TrailerSlot) -> Box<dyn hash::AnyReader> {
    let blob = body.unwrap_or_else(|| StreamingBlob::from_bytes(bytes::Bytes::new()));
    let data = blob.map_err(std::io::Error::other);
    let tail = futures::stream::once(async move {
        copy_trailers(trailing.as_ref(), &slot);
        futures::stream::empty::<Result<bytes::Bytes, std::io::Error>>()
    })
    .flatten();
    let reader = tokio_util::io::StreamReader::new(data.chain(tail).boxed());
    Box::new(hash::PlainReader(Box::new(hash::SyncAdapter(reader))))
}

fn copy_trailers(trailing: Option<&TrailingHeaders>, slot: &TrailerSlot) {
    let Some(headers) = trailing.and_then(|t| t.take()) else { return };
    let mut dst = slot.lock().unwrap();
    for (k, v) in headers.iter() {
        dst.AddBytes(k.as_str(), v.as_bytes());
    }
}
