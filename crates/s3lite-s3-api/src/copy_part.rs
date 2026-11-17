//! UploadPartCopy: a part of a multipart upload is the byte range of an existing object. The source is read like a copy
//! source (`copy_src`), the part goes through the treatment the upload decided (compression, SSE) in `copy_part_pipe`.
use crate::convert::{etag, non_empty, ts};
use crate::copy::{options, refuse_federation};
use crate::copy_part_pipe::Stage;
use crate::copy_range::Range;
use crate::copy_src::{self, Opened, ReadPlan, Source};
use crate::errors::{from_api, from_code};
use crate::part::check_part_number;
use crate::put_enc;
use crate::put_reply::stamp_request_id;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{CopyPartSpec, CopySpec, UploadRef};
use s3lite_services::cmd::{
    copyDstOpts, hasReplicaStatus, isMaxObjectSize, replicationPermissionAllowed, tryDecryptETag, ObjRef,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::encrypt;
use s3lite_types::cmd::{HTTPRangeSpecMethods, MultipartInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ErrAccessDenied, ErrEntityTooLarge, ErrNotImplemented};
use s3s::dto::{CopyPartResult, UploadPartCopyInput, UploadPartCopyOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) async fn upload_part_copy(req: S3Request<UploadPartCopyInput>) -> S3Result<S3Response<UploadPartCopyOutput>> {
    let job = Job::prepare(&req).await?;
    let opened = job.open().await?;
    let span = job.span(&opened.info).await?;
    let mi = job.w.cx.objects.GetMultipartInfo(&job.w.cx.ctx, job.upload(), job.dst_opts.clone()).await;
    let mi = mi.map_err(|e| job.w.fail(&e))?;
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
    async fn prepare(req: &S3Request<UploadPartCopyInput>) -> S3Result<Job> {
        let i = &req.input;
        let mut w = Write::open("CopyObjectPart", req, &i.bucket, &i.key)?;
        if crypto::S3KMS.IsRequested(&w.shim.Header.to_header_map()) {
            return Err(from_code(ErrNotImplemented)); // SSE-KMS is not supported on parts
        }
        let src = Source::parse(&w.cx, &w.shim.Header.Get(xhttp::AmzCopySource), false)?;
        src.authorize_potential(&w.cx).await?;
        admit_replication(&mut w).await?;
        check_part_number(i.part_number)?;
        let (src_opts, dst_opts) = options(&w, &src).await?;
        let h = &w.shim.Header;
        let range = Range::parse(h.contains_key(xhttp::AmzCopySourceRange).then(|| h.Get(xhttp::AmzCopySourceRange)).as_deref());
        Ok(Job { w, src, src_opts, dst_opts, upload_id: i.upload_id.clone(), part_id: i.part_number, range })
    }

    fn upload(&self) -> UploadRef<'_> {
        UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id)
    }

    /// The source is read (without locks) with the version and the SSE-C key of the copy source.
    async fn open(&self) -> S3Result<Opened> {
        let mut opts = ObjectOptions { VersionID: self.src_opts.VersionID.clone(), ..Default::default() };
        if self.src_opts.ServerSideEncryption.is_some() {
            opts.ServerSideEncryption = encrypt::SSE(self.src_opts.ServerSideEncryption.clone());
        }
        let plan = ReadPlan { opts, range: self.range.spec.clone(), range_err: self.range.failure.clone() };
        copy_src::open(&self.w, &self.src, &self.w.cx.ctx, plan).await
    }

    /// What the source is worth: the quota, the range against the size, the largest part.
    async fn span(&self, info: &ObjectInfo) -> S3Result<Span> {
        let actual = info.GetActualSize().map_err(|e| self.w.fail(&e))?;
        self.w.enforce_quota(actual).await?;
        self.range.check(actual).map_err(from_api)?;
        let (offset, length) = self.range.spec.GetOffsetLength(actual).map_err(|e| self.w.fail(&e))?;
        if isMaxObjectSize(length) {
            return Err(from_code(ErrEntityTooLarge));
        }
        refuse_federation(&self.w, &self.src).await?;
        Ok(Span { offset, length })
    }

    async fn stage(&self, opened: &Opened, span: &Span, mi: &MultipartInfo) -> S3Result<(Stage, ObjectOptions)> {
        let mut stage = Stage::build(&self.w, &opened.reader, span, mi)?;
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        let mut dst = copyDstOpts(&self.w.state.buckets, &self.w.cx.ctx, &self.w.shim, target, Some(mi.UserDefined.clone()))
            .await
            .map_err(|e| self.w.fail(&e))?;
        dst.IndexCB = stage.index.take();
        stage.encrypt(&self.w, (&self.upload_id, self.part_id), mi, &mut dst).await?;
        Ok((stage, dst))
    }

    /// The part is copied into the upload; the key of the part is handed back for the ETag the client sees.
    async fn store(
        &self,
        mut info: ObjectInfo,
        stage: Stage,
        dst_opts: ObjectOptions,
        span: &Span,
    ) -> S3Result<(PartInfo, crypto::ObjectKey)> {
        info.Reader = Some(stage.reader.clone());
        info.PutObjReader = Some(Arc::new(stage.preader));
        let copy = CopySpec {
            srcBucket: &self.src.bucket,
            srcObject: &self.src.object,
            dstBucket: &self.w.bucket,
            dstObject: &self.w.key,
            srcInfo: info,
            srcOpts: self.src_opts.clone(),
            dstOpts: dst_opts,
        };
        let length = if stage.compressed { -1 } else { span.length };
        let spec = CopyPartSpec { copy, uploadID: &self.upload_id, partID: self.part_id, startOffset: span.offset, length };
        let part = self.w.cx.objects.CopyObjectPart(&self.w.cx.ctx, spec).await.map_err(|e| self.w.fail(&e))?;
        Ok((part, stage.key))
    }

    fn reply(&self, part: PartInfo, key: &crypto::ObjectKey, mi: &MultipartInfo) -> S3Result<S3Response<UploadPartCopyOutput>> {
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        let shown = self.shown_etag(&part.ETag, key, mi, &mut sink);
        let mut resp = S3Response::new(output(&part, &shown, &self.src_opts.VersionID));
        sink.apply(&mut resp);
        Ok(resp)
    }

    /// The ETag the client sees; the SSE headers of the upload go to the reply.
    fn shown_etag(&self, stored: &str, key: &crypto::ObjectKey, mi: &MultipartInfo, sink: &mut Sink) -> String {
        if !crypto::IsEncrypted(&mi.UserDefined).1 {
            return stored.to_string();
        }
        let mut scratch = ObjectInfo { ETag: stored.to_string(), UserDefined: mi.UserDefined.clone(), ..Default::default() };
        put_enc::echo(&self.w, &mut scratch, key, sink.writer());
        let sse_s3 = crypto::S3.IsRequested(&self.w.shim.Header.to_header_map()) || crypto::S3.IsEncrypted(&mi.UserDefined);
        tryDecryptETag(&key.0[..], stored, sse_s3)
    }
}

/// A trusted replication source may name the replica status; any other request loses the internal replication headers.
async fn admit_replication(w: &mut Write) -> S3Result<()> {
    let replica = hasReplicaStatus(&w.shim.Header);
    if replica && !replicationPermissionAllowed(&w.cx.auth(), &w.cx.ctx, &w.shim, ObjRef { bucket: &w.bucket, object: &w.key }, policy::ReplicateObjectAction).await {
        return Err(from_code(ErrAccessDenied));
    }
    w.apply_trust();
    Ok(())
}

/// The CopyPartResult document (ETag, time, the part's checksums) and the version of the source that was read.
fn output(part: &PartInfo, shown: &str, source_version: &str) -> UploadPartCopyOutput {
    let result = CopyPartResult {
        e_tag: etag(shown),
        last_modified: Some(ts(&part.LastModified)),
        checksum_crc32: non_empty(&part.ChecksumCRC32),
        checksum_crc32c: non_empty(&part.ChecksumCRC32C),
        checksum_sha1: non_empty(&part.ChecksumSHA1),
        checksum_sha256: non_empty(&part.ChecksumSHA256),
        checksum_crc64nvme: non_empty(&part.ChecksumCRC64NVME),
        ..Default::default()
    };
    UploadPartCopyOutput { copy_part_result: Some(result), copy_source_version_id: non_empty(source_version), ..Default::default() }
}
