use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::etag as etagpkg;
use s3lite_services::internal::http as xhttp;
use crate::convert::non_empty;
use crate::errors::from_code;
use crate::read::sse_headers;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::UploadRef;
use s3lite_services::cmd::{
    ObjSweeper, new_obj_sweeper,
};
use s3lite_services::internal::hash;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::api_errors::{
    ERR_INVALID_PART_ORDER, ERR_INVALID_REQUEST,
    ERR_MISSING_PART,
};
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, ChecksumAlgorithm, ChecksumType,
    CompleteMultipartUploadInput, CompleteMultipartUploadOutput, CompletedPart,
    CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use crate::multipart::init::Init;
use crate::multipart::constants::FAST_COMPLETION;
use crate::multipart::finished::Finished;
use crate::multipart::complete::Complete;

pub(crate) async fn create(request: S3Request<CreateMultipartUploadInput>) -> S3Result<S3Response<CreateMultipartUploadOutput>> {
    let mut init = Init::prepare(&request).await?;
    init.encryption().await?;
    init.metadata_and_lock().await?;
    let verdict = init.options().await?;
    let started = init.w.cx.objects.new_multipart_upload(&init.w.cx.ctx, &init.w.bucket, &init.w.key, init.opts.clone()).await;
    if let Some(refused) = verdict.lock().unwrap().take() {
        return Err(refused);
    }
    let res = started.map_err(|error| init.w.fail(&error))?;
    let out = CreateMultipartUploadOutput {
        bucket: Some(init.w.bucket.clone()),
        key: Some(init.w.key.clone()),
        upload_id: Some(res.upload_id),
        checksum_algorithm: non_empty(&res.checksum_algo).map(ChecksumAlgorithm::from),
        checksum_type: non_empty(&res.checksum_type).map(ChecksumType::from),
        ..Default::default()
    };
    let mut response = S3Response::new(out);
    if !init.raw_ssec {
        let stored = ObjectInfo { user_defined: init.metadata, ..Default::default() };
        sse_headers(&mut response.headers, &init.w.head.headers, &stored);
    }
    Ok(response)
}

pub(crate) async fn complete(request: S3Request<CompleteMultipartUploadInput>) -> S3Result<S3Response<CompleteMultipartUploadOutput>> {
    let job = Complete::prepare(&request).await?;
    completion_response(tokio::spawn(job.execute())).await
}

async fn completion_response(mut task: tokio::task::JoinHandle<Finished>) -> S3Result<S3Response<CompleteMultipartUploadOutput>> {
    match tokio::time::timeout(*FAST_COMPLETION, &mut task).await {
        Ok(joined) => {
            let (out, sink) = finish_task(joined)?;
            let mut response = S3Response::new(out);
            sink.apply(&mut response);
            Ok(response)
        }
        Err(_) => Ok(S3Response::new(CompleteMultipartUploadOutput { future: Some(keep_alive(task)), ..Default::default() })),
    }
}

/// The completion still running: the reply streams keep-alive whitespace until it resolves.
fn keep_alive(task: tokio::task::JoinHandle<Finished>) -> futures::future::BoxFuture<'static, S3Result<CompleteMultipartUploadOutput>> {
    Box::pin(async move { finish_task(task.await).map(|(out, _headers)| out) })
}

fn finish_task(joined: Result<Finished, tokio::task::JoinError>) -> Finished {
    joined.map_err(s3s::S3Error::internal_error)?
}

/// The parts the client lists: at least one, strictly increasing by part number (gaps are fine, repeats are not).
pub(super) fn parts_of(i: &CompleteMultipartUploadInput) -> S3Result<Vec<CompletePart>> {
    let listed: &[CompletedPart] = i.multipart_upload.as_ref().and_then(|upload| upload.parts.as_deref()).unwrap_or(&[]);
    if listed.is_empty() {
        return Err(from_code(ERR_MISSING_PART));
    }
    let parts: Vec<CompletePart> = listed.iter().map(to_part).collect();
    if parts.windows(2).any(|w| w[0].part_number >= w[1].part_number) {
        return Err(from_code(ERR_INVALID_PART_ORDER));
    }
    Ok(parts)
}

fn to_part(part: &CompletedPart) -> CompletePart {
    let tag = part.e_tag.as_ref().map(|etag| etag.value().to_string()).unwrap_or_default();
    CompletePart {
        part_number: part.part_number.unwrap_or(0),
        e_tag: tag,
        checksum_crc32: part.checksum_crc32.clone().unwrap_or_default(),
        checksum_crc32_c: part.checksum_crc32c.clone().unwrap_or_default(),
        checksum_sha1: part.checksum_sha1.clone().unwrap_or_default(),
        checksum_sha256: part.checksum_sha256.clone().unwrap_or_default(),
        checksum_crc64_nvme: part.checksum_crc64nvme.clone().unwrap_or_default(),
        ..Default::default()
    }
}

/// Retention and governance headers do not belong to the completion; they must not reach the lock check.
pub(super) fn refuse_lock_headers(writer: &Write) -> S3Result<()> {
    let headers = &writer.head.headers;
    if objectlock::is_object_lock_requested(headers) || objectlock::is_object_lock_governance_bypass_set(headers) {
        return Err(from_code(ERR_INVALID_REQUEST));
    }
    Ok(())
}

pub(super) async fn versioning(writer: &Write) -> (bool, bool) {
    let sys = &writer.state.buckets.bucket_versioning_sys;
    (sys.prefix_enabled(&writer.bucket, &writer.key).await, sys.prefix_suspended(&writer.bucket, &writer.key).await)
}

/// The sweeper that removes the tiered copy of the version the completion replaces.
pub(super) async fn sweeper(writer: &Write, info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn, state: (bool, bool)) -> ObjSweeper {
    let mut os = new_obj_sweeper(&writer.bucket, &writer.key);
    os.with_versioning(state.0, state.1);
    if !writer.state.tiers.tier_config_mgr.empty()
        && let Ok(goi) = info(writer.cx.ctx.clone(), writer.bucket.clone(), writer.key.clone(), os.get_opts()).await
    {
        os.set_transition_state(goi.transitioned_object);
    }
    os
}

/// MD5 over the part digests plus `-N`, independent of encryption (what the object layer stores as the ETag).
pub(super) fn multipart_etag(parts: &[CompletePart]) -> String {
    let tags: Vec<etagpkg::ETag> = parts.iter().filter_map(|part| etagpkg::parse_text(&part.e_tag).ok()).collect();
    etagpkg::multipart(&tags).string()
}

pub(super) fn fill_checksums(out: &mut CompleteMultipartUploadOutput, cs: &HashMap<String, String>) {
    let get = |checksum_type: hash::ChecksumType| cs.get(&checksum_type.string()).cloned();
    out.checksum_crc32 = get(hash::CHECKSUM_CRC32);
    out.checksum_crc32c = get(hash::CHECKSUM_CRC32_C);
    out.checksum_sha1 = get(hash::CHECKSUM_SHA1);
    out.checksum_sha256 = get(hash::CHECKSUM_SHA256);
    out.checksum_crc64nvme = get(hash::CHECKSUM_CRC64_NVME);
    out.checksum_type = cs.get(xhttp::AMZ_CHECKSUM_TYPE).filter(|value| !value.is_empty()).cloned().map(ChecksumType::from);
}

pub(crate) async fn abort(request: S3Request<AbortMultipartUploadInput>) -> S3Result<S3Response<AbortMultipartUploadOutput>> {
    let i = &request.input;
    let context = crate::ctx::Cx::of(&request);
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    // aborting an upload that is gone is not an error
    if let Err(error) = context.objects.abort_multipart_upload(&context.ctx, upload, ObjectOptions::default()).await
        && s3lite_errkit::find::<_, s3lite_types::cmd::InvalidUploadID>(&error).is_none()
    {
        return Err(context.fail(&error));
    }
    Ok(S3Response::with_status(AbortMultipartUploadOutput::default(), http::StatusCode::NO_CONTENT))
}

#[cfg(test)]
mod tests;
