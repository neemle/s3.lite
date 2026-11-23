use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use s3lite_services::cmd::{
    HostPorts, LC_EVENT_SRC_S3_PUT_OBJECT, ObjRef, ObjSweeper, ReqHead,
    enqueue_transition_immediate, extract_metadata_from_req, get_must_replicate_options,
    is_compressible, is_max_object_size, is_raw_ssec_replica, is_replica_trusted,
    must_get_uuid_bytes, new_obj_sweeper, new_s2_compress_reader, put_opts_from_req,
};
use http::HeaderMap;
use crate::chain::{Chain, CloseGuard, IndexFn, index_fn};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put_enc;
use crate::put_pre::{Mode, Verdict, install};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use futures::{StreamExt, TryStreamExt};
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, event, hash};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_INVALID_CHECKSUM, ERR_INVALID_COPY_SOURCE, ERR_INVALID_DIGEST,
    ERR_INVALID_STORAGE_CLASS, ERR_MISSING_CONTENT_LENGTH, ERR_NOT_IMPLEMENTED,
};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use crate::put::constants::EMPTY_SHA256;
use crate::put::origin::Origin;
use crate::put::job::Job;
use crate::put::input::Input;
use crate::put::compression::Compression;
use crate::put::hash_mode::HashMode;
use crate::put::trailers::Trailers;

pub(crate) async fn put_object(request: S3Request<PutObjectInput>) -> S3Result<S3Response<PutObjectOutput>> {
    put_object_as(request, Origin::PUT).await
}

pub(crate) async fn put_object_as(mut request: S3Request<PutObjectInput>, origin: Origin) -> S3Result<S3Response<PutObjectOutput>> {
    let mut job = Job::prepare(&request, origin).await?;
    let body = body_reader(request.input.body.take(), request.trailing_headers.clone(), job.trailers.clone());
    let mut pipe = job.pipeline(body)?;
    let verdict = job.preconditions();
    let info = object_info_fn(&job.w);
    job.object_lock(&info).await?;
    job.replication_state().await;
    let key = put_enc::encrypt(&job.w, &mut pipe, &mut job.metadata, &mut job.opts).await?;
    let sweeper = job.sweeper(&info).await;
    let object_info = job.store(pipe, &verdict).await?;
    job.finish(object_info, key, sweeper).await
}

/// Copy-source, storage class and Content-MD5 are rejected before anything is read; returns the declared MD5 (hex).
pub(super) fn precheck(head: &ReqHead) -> S3Result<String> {
    if head.headers.contains_key(xhttp::AMZ_COPY_SOURCE) {
        return Err(from_code(ERR_INVALID_COPY_SOURCE));
    }
    let class = head.value(xhttp::AMZ_STORAGE_CLASS);
    if !class.is_empty() && !storageclass::is_valid(&class) {
        return Err(from_code(ERR_INVALID_STORAGE_CLASS));
    }
    etagpkg::from_content_md5(&head.headers.clone()).map(|error| error.string()).map_err(|_| from_code(ERR_INVALID_DIGEST))
}

pub(crate) fn checked_size(content_length: Option<i64>) -> S3Result<i64> {
    let size = content_length.filter(|length| *length >= 0).ok_or_else(|| from_code(ERR_MISSING_CONTENT_LENGTH))?;
    if is_max_object_size(size) {
        return Err(from_code(ERR_ENTITY_TOO_LARGE));
    }
    Ok(size)
}

/// The user metadata and system headers to store; the object tagging header must hold valid tags.
pub(crate) fn metadata_of(writer: &mut Write) -> S3Result<HashMap<String, String>> {
    let metadata = extract_metadata_from_req(&writer.cx.ctx, &mut writer.head).map_err(|error| writer.fail(&error))?;
    let tagging = metadata.get(xhttp::AMZ_OBJECT_TAGGING).cloned().unwrap_or_default();
    if !tagging.is_empty() {
        tags::parse_object_tags(&tagging).map_err(|error| writer.fail(&error))?;
    }
    Ok(metadata)
}

pub(super) async fn put_opts(writer: &Write, metadata: &mut HashMap<String, String>) -> S3Result<ObjectOptions> {
    let target = ObjRef { bucket: &writer.bucket, object: &writer.key };
    let options = put_opts_from_req(&writer.state.buckets, &writer.cx.ctx, &writer.head, target, Some(metadata.clone())).await.map_err(|error| writer.fail(&error))?;
    if options.replication_request && !options.replication_source_tagging_timestamp.is_zero() {
        let key = format!("{}{}", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER, s3lite_types::reloc::replication::TAGGING_TIMESTAMP);
        metadata.insert(key, options.replication_source_tagging_timestamp.to_rfc3339_nano());
    }
    Ok(options)
}

/// The object layer's `GetObjectInfo` as the callback the lock and sweep helpers take.
pub(crate) fn object_info_fn(writer: &Write) -> GetObjectInfoFn {
    let objects = writer.cx.objects.clone();
    Arc::new(move |ctx, bucket, object, options| {
        let objects = objects.clone();
        Box::pin(async move { objects.get_object_info(&ctx, &bucket, &object, options).await })
    })
}

/// Compresses the body; the client's bytes (size, MD5, checksum) are verified before the compressor sees them.
pub(super) fn compress(writer: &Write, input: Input, metadata: &mut HashMap<String, String>, trailers: &Trailers) -> S3Result<(Input, Compression)> {
    let prefix = s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
    metadata.insert(format!("{prefix}compression"), s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.to_string());
    metadata.insert(format!("{prefix}actual-size"), input.size.to_string());
    let actual = hash::new_reader(&writer.cx.ctx, input.reader, hash::Options { size: input.size, md5_hex: input.md5.to_string(), sha256_hex: input.sha256.to_string(), actual_size: input.actual, ..Default::default() }).map_err(|error| writer.fail(&error))?;
    actual.add_checksum(&writer.head.headers, Some(trailers.clone()), false).map_err(|_| from_code(ERR_INVALID_CHECKSUM))?;
    Ok(compressed(writer, Arc::new(actual), input.size))
}

/// The compressor over the verified plaintext reader; what it hands on is of unknown size.
pub(crate) fn compressed(writer: &Write, actual: Arc<hash::Reader>, size: i64) -> (Input, Compression) {
    let checksum = actual.checksum();
    let wants_encryption = crypto::requested(&writer.head.headers);
    let (s2c, cb) = new_s2_compress_reader(Box::new(hash::ArcReaderIo(actual.clone())), size, wants_encryption);
    let s2c: Arc<dyn s3lite_rt::io::ReadCloser> = Arc::from(s2c);
    let stream = Chain::wrap(Box::new(crate::chain::CloserRead(s2c.clone())), actual).boxed();
    let comp = Compression { index: Some(index_fn(cb)), checksum, guard: CloseGuard(Some(s2c)) };
    (Input { reader: stream, size: -1, actual: size, md5: String::new(), sha256: String::new() }, comp)
}

/// The hash reader of the stored stream (a UUID stands for the MD5 where the content hash is not an ETag).
pub(crate) fn hashed(writer: &Write, input: Input, mode: HashMode, trailers: &Trailers) -> S3Result<Arc<hash::Reader>> {
    let opts = hash::Options {
        size: input.size,
        md5_hex: input.md5,
        sha256_hex: input.sha256,
        actual_size: input.actual,
        force_md5: force_md5(writer.state.host_ports(), &writer.head.headers, mode.kms),
        ..Default::default()
    };
    let reader = hash::new_reader(&writer.cx.ctx, input.reader, opts).map_err(|error| writer.fail(&error))?;
    if input.size >= 0 || mode.ignore_checksum_value {
        reader.add_checksum(&writer.head.headers, Some(trailers.clone()), mode.ignore_checksum_value).map_err(|_| from_code(ERR_INVALID_CHECKSUM))?;
    }
    Ok(Arc::new(reader))
}

/// A random UUID replaces the MD5 ETag for SSE-KMS and SSE-C requests (and outside strict S3 compatibility) unless the
/// client asked for MD5 verification.
fn force_md5(rt: HostPorts<'_>, headers: &HeaderMap, kms: bool) -> Vec<u8> {
    let random = kms || crypto::SSEC.is_requested(headers) || !rt.options.server_ctxt().strict_s3_compat;
    if !etagpkg::content_md5_requested(headers) && random { must_get_uuid_bytes() } else { Vec::new() }
}

/// The SHA-256 the client declared for the payload (the query of a presigned request first, then the header); none when it
/// declared none, an unsigned or a streaming payload (s3s verifies the chunk signatures itself), or the hash of the empty
/// body with a body, which a deployment without strict S3 compatibility lets pass.
pub(crate) fn payload_sha256(rt: HostPorts<'_>, head: &ReqHead) -> String {
    let queried = head.form().contains_key("X-Amz-Credential").then(|| head.form().get_value("X-Amz-Content-Sha256")).filter(|value| !value.is_empty());
    let declared = queried.unwrap_or_else(|| head.value("X-Amz-Content-Sha256"));
    let broken_client = declared == EMPTY_SHA256 && head.content_length > 0 && !rt.options.server_ctxt().strict_s3_compat;
    if declared.starts_with("STREAMING-") || declared == "UNSIGNED-PAYLOAD" || broken_client { String::new() } else { declared }
}

pub(crate) fn trailer_slot() -> Trailers {
    Arc::new(Mutex::new(http::HeaderMap::new()))
}

/// The s3s body (a stream of chunks, already de-chunked and signature-checked for aws-chunked uploads) as the blocking
/// reader the hash reader consumes. s3s hands the trailing headers of an aws-chunked upload to the implementation and does
/// not verify the checksum in them: at the end of the stream they are copied into the slot the hash reader verifies.
pub(crate) fn body_reader(body: Option<StreamingBlob>, trailing: Option<TrailingHeaders>, slot: Trailers) -> Box<dyn hash::AnyReader> {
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

fn copy_trailers(trailing: Option<&TrailingHeaders>, slot: &Trailers) {
    let Some(headers) = trailing.and_then(|trailer| trailer.take()) else { return };
    let mut destination = slot.lock().unwrap();
    for (k, header_value) in headers.iter() {
        destination.append(k.clone(), header_value.clone());
    }
}
