//! UploadPartCopy: a part of a multipart upload is the byte range of an existing object. The source is read like a copy
//! source (`copy_src`), the part goes through the treatment the upload decided (compression, SSE) in `copy_part_pipe`.
use crate::convert::{etag, non_empty, ts};
use crate::copy::{options, refuse_federation};
use crate::copy_part_pipe::Stage;
use crate::copy_range::Range;
use crate::copy_src::{self, Opened, ReadPlan, Source};
use crate::errors::{from_api, from_code};
use crate::part::{MAX_PART_SIZE, check_part_number};
use crate::put_enc;
use crate::put_reply::stamp_request_id;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{CopyPartSpec, CopySpec, UploadRef};
use s3lite_services::cmd::{
    has_replica_status, replication_permission_allowed, try_decrypt_e_tag, ObjRef,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::encrypt;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_ENTITY_TOO_LARGE, ERR_INTERNAL_ERROR, ERR_NOT_IMPLEMENTED};
use s3s::dto::{CopyPartResult, UploadPartCopyInput, UploadPartCopyOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

#[cfg(test)]
mod quota_tests;

#[cfg(test)]
mod etag_tests;

pub(crate) async fn upload_part_copy(request: S3Request<UploadPartCopyInput>) -> S3Result<S3Response<UploadPartCopyOutput>> {
    let job = Job::prepare(&request).await?;
    let opened = job.open().await?;
    let span = job.span(&opened.info).await?;
    let mi = job.w.cx.objects.get_multipart_info(&job.w.cx.ctx, job.upload(), job.dst_opts.clone()).await;
    let mi = mi.map_err(|error| job.w.fail(&error))?;
    let (stage, dst_opts) = job.stage(&opened, &span, &mi).await?;
    let (part, key) = job.store(opened.info.clone(), stage, dst_opts, &span).await?;
    job.reply(part, &key, &mi)
}

/// The bytes of the source that become the part.
pub(crate) struct Span {
    pub offset: i64,
    pub length: i64,
}

struct Job {
    w: Write,
    src: Source,
    src_opts: ObjectOptions,
    dst_opts: ObjectOptions,
    upload_id: String,
    part_id: i32,
    range: Range,
}

impl Job {
    async fn prepare(request: &S3Request<UploadPartCopyInput>) -> S3Result<Job> {
        let i = &request.input;
        let mut w = Write::open(request, &i.bucket, &i.key);
        if crypto::S3KMS.is_requested(&w.head.headers) {
            return Err(from_code(ERR_NOT_IMPLEMENTED)); // SSE-KMS is not supported on parts
        }
        let src = Source::parse(&w.cx, &w.head.value(xhttp::AMZ_COPY_SOURCE), false)?;
        src.authorize_potential(&w.cx).await?;
        admit_replication(&mut w).await?;
        check_part_number(i.part_number)?;
        let (src_opts, dst_opts) = options(&w, &src).await?;
        let headers = &w.head.headers;
        let range = Range::parse(headers.contains_key(xhttp::AMZ_COPY_SOURCE_RANGE).then(|| xhttp::hdr::get(headers, xhttp::AMZ_COPY_SOURCE_RANGE)).as_deref());
        Ok(Job { w, src, src_opts, dst_opts, upload_id: i.upload_id.clone(), part_id: i.part_number, range })
    }

    fn upload(&self) -> UploadRef<'_> {
        UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id)
    }

    /// The source is read (without locks) with the version and the SSE-C key of the copy source.
    async fn open(&self) -> S3Result<Opened> {
        let options = ObjectOptions { version_id: self.src_opts.version_id.clone(), server_side_encryption: self.src_opts.server_side_encryption.clone(), ..Default::default() };
        let plan = ReadPlan { opts: options, range: self.range.spec.clone(), range_err: self.range.failure.clone() };
        copy_src::open(&self.w, &self.src, &self.w.cx.ctx, plan).await
    }

    /// The selected range, checked against the source size and the destination quota.
    async fn span(&self, info: &ObjectInfo) -> S3Result<Span> {
        let actual = info.get_actual_size().map_err(|error| self.w.fail(&error))?;
        if actual < 0 {
            return Err(from_code(ERR_INTERNAL_ERROR));
        }
        self.range.check(actual).map_err(from_api)?;
        let (offset, length) = match &self.range.spec {
            // The parser orders the explicit endpoints, and check bounds the last byte by the source size.
            Some(range) => (range.start, range.end - range.start + 1),
            None => (0, actual),
        };
        self.w.enforce_quota(length).await?;
        if length > MAX_PART_SIZE {
            return Err(from_code(ERR_ENTITY_TOO_LARGE));
        }
        refuse_federation(&self.w, &self.src).await?;
        Ok(Span { offset, length })
    }

    async fn stage(&self, opened: &Opened, span: &Span, mi: &MultipartInfo) -> S3Result<(Stage, ObjectOptions)> {
        let mut stage = Stage::build(&self.w, &opened.reader, span, mi)?;
        let mut destination = self.dst_opts.clone();
        destination.user_defined = mi.user_defined.clone();
        if destination.server_side_encryption.is_none() && crypto::S3.is_encrypted(&mi.user_defined) {
            destination.server_side_encryption = Some(encrypt::new_sse());
        }
        destination.index_cb = stage.index.take();
        stage.encrypt(&self.w, (&self.upload_id, self.part_id), mi, &mut destination).await?;
        Ok((stage, destination))
    }

    /// The part is copied into the upload; the key of the part is handed back for the ETag the client sees.
    async fn store(
        &self,
        mut info: ObjectInfo,
        stage: Stage,
        dst_opts: ObjectOptions,
        span: &Span,
    ) -> S3Result<(PartInfo, crypto::ObjectKey)> {
        info.reader = Some(stage.reader.clone());
        info.put_obj_reader = Some(Arc::new(stage.preader));
        let copy = CopySpec {
            src_bucket: &self.src.bucket,
            src_object: &self.src.object,
            dst_bucket: &self.w.bucket,
            dst_object: &self.w.key,
            src_info: info,
            src_opts: self.src_opts.clone(),
            dst_opts: dst_opts,
        };
        let length = if stage.compressed { -1 } else { span.length };
        let spec = CopyPartSpec { copy, upload_id: &self.upload_id, part_id: self.part_id, start_offset: span.offset, length };
        let part = self.w.cx.objects.copy_object_part(&self.w.cx.ctx, spec).await.map_err(|error| self.w.fail(&error))?;
        Ok((part, stage.key))
    }

    fn reply(&self, part: PartInfo, key: &crypto::ObjectKey, mi: &MultipartInfo) -> S3Result<S3Response<UploadPartCopyOutput>> {
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        let shown = self.shown_etag(&part.e_tag, key, mi, &mut sink);
        let mut response = S3Response::new(output(&part, &shown, &self.src_opts.version_id));
        sink.apply(&mut response);
        Ok(response)
    }

    /// The ETag the client sees; the SSE headers of the upload go to the reply.
    fn shown_etag(&self, stored: &str, key: &crypto::ObjectKey, mi: &MultipartInfo, sink: &mut Sink) -> String {
        let (kind, encrypted) = crypto::is_encrypted(&mi.user_defined);
        if !encrypted {
            return stored.to_string();
        }
        let mut scratch = ObjectInfo { e_tag: stored.to_string(), user_defined: mi.user_defined.clone(), ..Default::default() };
        put_enc::echo(&self.w, &mut scratch, key, &mut sink.headers);
        try_decrypt_e_tag(&key.0[..], stored, kind == crypto::S3)
    }
}

/// A trusted replication source may name the replica status; any other request loses the internal replication headers.
async fn admit_replication(writer: &mut Write) -> S3Result<()> {
    let replica = has_replica_status(&writer.head.headers);
    if replica && !replication_permission_allowed(&writer.cx.auth(), &writer.cx.ctx, &writer.head, ObjRef { bucket: &writer.bucket, object: &writer.key }, policy::REPLICATE_OBJECT_ACTION).await {
        return Err(from_code(ERR_ACCESS_DENIED));
    }
    writer.apply_trust();
    Ok(())
}

/// The CopyPartResult document (ETag, time, the part's checksums) and the version of the source that was read.
fn output(part: &PartInfo, shown: &str, source_version: &str) -> UploadPartCopyOutput {
    let result = CopyPartResult {
        e_tag: etag(shown),
        last_modified: Some(ts(&part.last_modified)),
        checksum_crc32: non_empty(&part.checksum_crc32),
        checksum_crc32c: non_empty(&part.checksum_crc32_c),
        checksum_sha1: non_empty(&part.checksum_sha1),
        checksum_sha256: non_empty(&part.checksum_sha256),
        checksum_crc64nvme: non_empty(&part.checksum_crc64_nvme),
        ..Default::default()
    };
    UploadPartCopyOutput { copy_part_result: Some(result), copy_source_version_id: non_empty(source_version), ..Default::default() }
}
