//! Multipart: create, complete and abort (UploadPart is in `put`, it shares the body pipeline).
use s3lite_types::reloc::api_errors::{ErrInvalidChecksum, ErrInvalidPart, ErrInvalidPartOrder, ErrMalformedXML};
use crate::convert::{etag, non_empty};
use crate::ctx::Cx;
use crate::errors::from_code;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::UploadRef;
use s3lite_services::cmd::{app, completeMultipartOpts, extractMetadataFromReq, putOptsFromReq, ObjRef};

use s3lite_services::internal::{etag as etagpkg, hash};
use s3lite_types::cmd::CompletePart;
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, CompleteMultipartUploadInput, CompleteMultipartUploadOutput,
    ChecksumAlgorithm, ChecksumType, CompletedPart, CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};

pub(crate) async fn create(req: S3Request<CreateMultipartUploadInput>) -> S3Result<S3Response<CreateMultipartUploadOutput>> {
    let (bucket, key) = (req.input.bucket.clone(), req.input.key.clone());
    let cx = Cx::of("NewMultipartUpload", &req, &bucket, &key)?;
    let mut shim = cx.shim.clone();
    let metadata = extractMetadataFromReq(&cx.ctx, &mut shim).map_err(|e| cx.fail(&e))?;
    let mut opts = putOptsFromReq(&app().buckets, &cx.ctx, &shim, ObjRef { bucket: &bucket, object: &key }, Some(metadata.clone())).await.map_err(|e| cx.fail(&e))?;
    opts.UserDefined.extend(metadata);
    want_checksum(&cx, &mut opts)?;
    let res = cx.objects.NewMultipartUpload(&cx.ctx, &bucket, &key, opts).await.map_err(|e| cx.fail(&e))?;
    let out = CreateMultipartUploadOutput {
        bucket: Some(bucket),
        key: Some(key),
        upload_id: Some(res.UploadID),
        checksum_algorithm: non_empty(&res.ChecksumAlgo).map(ChecksumAlgorithm::from),
        checksum_type: non_empty(&res.ChecksumType).map(ChecksumType::from),
        ..Default::default()
    };
    Ok(S3Response::new(out))
}

/// The checksum algorithm the client announced for the whole upload (`x-amz-checksum-algorithm`, `-type`).
fn want_checksum(cx: &Cx, opts: &mut ObjectOptions) -> S3Result<()> {
    if hash::GetContentChecksum(&cx.shim.Header).is_err() {
        return Err(from_code(ErrInvalidChecksum));
    }
    let kind = hash::NewChecksumHeader(&cx.shim.Header);
    if kind.Is(hash::ChecksumInvalid) {
        return Err(from_code(ErrInvalidChecksum));
    }
    if kind.IsSet() && !kind.Is(hash::ChecksumTrailing) {
        opts.WantChecksum = Some(hash::Checksum { Type: kind, ..Default::default() });
    }
    if let Some(wc) = opts.WantChecksum.as_mut() {
        wc.Type |= hash::ChecksumMultipart | hash::ChecksumIncludesMultipart;
    }
    Ok(())
}

pub(crate) async fn complete(req: S3Request<CompleteMultipartUploadInput>) -> S3Result<S3Response<CompleteMultipartUploadOutput>> {
    let i = &req.input;
    let cx = Cx::of("CompleteMultipartUpload", &req, &i.bucket, &i.key)?;
    let parts = parts_of(i)?;
    let mut opts = completeMultipartOpts(&cx.ctx, &cx.shim, &i.bucket, &i.key).map_err(|e| cx.fail(&e))?;
    let (versioned, suspended) = versioning(&i.bucket, &i.key).await;
    opts.Versioned = versioned;
    opts.VersionSuspended = suspended;
    opts.UserDefined.insert("etag".to_string(), multipart_etag(&parts));
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    let oi = cx.objects.CompleteMultipartUpload(&cx.ctx, upload, parts, opts).await.map_err(|e| cx.fail(&e))?;
    let out = CompleteMultipartUploadOutput {
        bucket: Some(i.bucket.clone()),
        key: Some(i.key.clone()),
        e_tag: etag(&oi.ETag),
        version_id: non_empty(&oi.VersionID),
        location: Some(format!("/{}/{}", i.bucket, i.key)),
        ..Default::default()
    };
    Ok(S3Response::new(out))
}

async fn versioning(bucket: &str, key: &str) -> (bool, bool) {
    let sys = &app().buckets.bucket_versioning_sys;
    (sys.PrefixEnabled(bucket, key).await, sys.PrefixSuspended(bucket, key).await)
}

fn parts_of(i: &CompleteMultipartUploadInput) -> S3Result<Vec<CompletePart>> {
    let listed: &[CompletedPart] = i.multipart_upload.as_ref().and_then(|m| m.parts.as_deref()).unwrap_or(&[]);
    if listed.is_empty() {
        return Err(from_code(ErrMalformedXML));
    }
    let parts: Vec<CompletePart> = listed.iter().map(to_part).collect();
    if parts.windows(2).any(|w| w[0].PartNumber >= w[1].PartNumber) {
        return Err(from_code(ErrInvalidPartOrder));
    }
    if parts.iter().any(|p| p.PartNumber < 1 || p.ETag.is_empty()) {
        return Err(from_code(ErrInvalidPart));
    }
    Ok(parts)
}

fn to_part(p: &CompletedPart) -> CompletePart {
    let tag = p.e_tag.as_ref().map(|e| e.value().to_string()).unwrap_or_default();
    CompletePart {
        PartNumber: p.part_number.unwrap_or(0),
        ETag: tag,
        ChecksumCRC32: p.checksum_crc32.clone().unwrap_or_default(),
        ChecksumCRC32C: p.checksum_crc32c.clone().unwrap_or_default(),
        ChecksumSHA1: p.checksum_sha1.clone().unwrap_or_default(),
        ChecksumSHA256: p.checksum_sha256.clone().unwrap_or_default(),
        ChecksumCRC64NVME: p.checksum_crc64nvme.clone().unwrap_or_default(),
        ..Default::default()
    }
}

/// MD5 over the part digests plus `-N`, independent of encryption (what the old handler hands to the object layer).
fn multipart_etag(parts: &[CompletePart]) -> String {
    let tags: Vec<etagpkg::ETag> = parts.iter().filter_map(|p| etagpkg::Parse(&p.ETag).ok()).collect();
    etagpkg::Multipart(&tags).String()
}

pub(crate) async fn abort(req: S3Request<AbortMultipartUploadInput>) -> S3Result<S3Response<AbortMultipartUploadOutput>> {
    let i = &req.input;
    let cx = Cx::of("AbortMultipartUpload", &req, &i.bucket, &i.key)?;
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    cx.objects.AbortMultipartUpload(&cx.ctx, upload, ObjectOptions::default()).await.map_err(|e| cx.fail(&e))?;
    Ok(S3Response::with_status(AbortMultipartUploadOutput::default(), http::StatusCode::NO_CONTENT))
}
