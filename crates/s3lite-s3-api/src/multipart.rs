//! CreateMultipartUpload, CompleteMultipartUpload and AbortMultipartUpload (UploadPart is in `part`, the listings in
//! `multipart_list`).
use crate::convert::{etag, non_empty};
use crate::errors::from_code;
use crate::put::object_info_fn;
use crate::put_enc;
use crate::put_pre::{install, Mode, Verdict};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::UploadRef;
use s3lite_services::cmd::{
    completeMultipartOpts, enqueueTransitionImmediate, getMustReplicateOptions, getObjectLocation, isCompressible,
    isRawSSECReplica, isTrustedReplication, lcEventSrc_s3CompleteMultipartUpload, newObjSweeper, objSweeper, putOptsFromReq,
    setEncryptionMetadata, ObjRef, ObjectInfoMetaCrypt, ObjectInfoMustReplicate,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, etag as etagpkg, event, hash, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::api_errors::{
    ErrInvalidChecksum, ErrInvalidPartOrder, ErrInvalidRequest, ErrInvalidStorageClass, ErrMissingPart,
};
use s3lite_types::reloc::replication::TaggingTimestamp;
use s3lite_types::reloc::reserved::{ReservedMetadataPrefix, ReservedMetadataPrefixLower};
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, ChecksumAlgorithm, ChecksumType, CompleteMultipartUploadInput,
    CompleteMultipartUploadOutput, CompletedPart, CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::LazyLock;
use std::time::Duration;

pub(crate) async fn create(req: S3Request<CreateMultipartUploadInput>) -> S3Result<S3Response<CreateMultipartUploadOutput>> {
    let mut init = Init::prepare(&req).await?;
    init.encryption().await?;
    init.metadata_and_lock().await?;
    let verdict = init.options().await?;
    let started = init.w.cx.objects.NewMultipartUpload(&init.w.cx.ctx, &init.w.bucket, &init.w.key, init.opts.clone()).await;
    if let Some(refused) = verdict.lock().unwrap().take() {
        return Err(refused);
    }
    let res = started.map_err(|e| init.w.fail(&e))?;
    let out = CreateMultipartUploadOutput {
        bucket: Some(init.w.bucket.clone()),
        key: Some(init.w.key.clone()),
        upload_id: Some(res.UploadID),
        checksum_algorithm: non_empty(&res.ChecksumAlgo).map(ChecksumAlgorithm::from),
        checksum_type: non_empty(&res.ChecksumType).map(ChecksumType::from),
        ..Default::default()
    };
    Ok(S3Response::new(out))
}

/// The state of an upload being created: the request, its metadata and the encryption metadata of the upload.
struct Init {
    w: Write,
    raw_ssec: bool,
    metadata: HashMap<String, String>,
    sse: HashMap<String, String>,
    opts: ObjectOptions,
}

impl Init {
    async fn prepare(req: &S3Request<CreateMultipartUploadInput>) -> S3Result<Init> {
        let i = &req.input;
        let mut w = Write::open("NewMultipartUpload", req, &i.bucket, &i.key)?;
        let (tags, present) = s3lite_services::cmd::getRequestHeaderOrQueryValue(&w.shim, xhttp::AmzObjectTagging);
        w.allowed(policy::PutObjectAction, present.then_some(tags.as_str())).await?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let raw_ssec = isRawSSECReplica(&w.shim.Header, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let class = w.shim.Header.Get(xhttp::AmzStorageClass);
        if !class.is_empty() && !storageclass::IsValid(&class) {
            return Err(from_code(ErrInvalidStorageClass));
        }
        Ok(Init { w, raw_ssec, metadata: HashMap::new(), sse: HashMap::new(), opts: ObjectOptions::default() })
    }

    /// The encryption metadata of the upload (sealed key, algorithm); the parts and the completion read it back.
    async fn encryption(&mut self) -> S3Result<()> {
        if !crypto::Requested(&self.w.shim.Header.to_header_map()) {
            return Ok(());
        }
        put_enc::check_combination(&self.w)?;
        if !self.raw_ssec {
            setEncryptionMetadata(&self.w.state.cfg, &self.w.shim, &self.w.bucket, &self.w.key, &mut self.sse).await.map_err(|e| self.w.fail(&e))?;
        }
        // completion has to know the object was written as a multipart upload
        self.sse.insert(format!("{ReservedMetadataPrefix}Encrypted-Multipart"), String::new());
        Ok(())
    }

    /// The metadata to store, validated tags, the replica markers, the object lock and the replication state.
    async fn metadata_and_lock(&mut self) -> S3Result<()> {
        self.metadata = crate::put::metadata_of(&mut self.w)?;
        self.w.replica_metadata(&mut self.metadata)?;
        let info = object_info_fn(&self.w);
        let lock = crate::put_lock::check(&self.w, &info, self.w.trust.replica).await?;
        let (stored, source) = self.replica_lock_inputs(&info).await?;
        crate::put_lock::apply(&mut self.metadata, stored, self.w.trust.replica, lock, source);
        let mopts = getMustReplicateOptions(&self.metadata, "", Default::default(), replication::ObjectReplicationType, &ObjectOptions::default());
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
        Ok(())
    }

    /// For a trusted replica: the lock state stored on the addressed version and the source timestamps that order the update.
    async fn replica_lock_inputs(
        &self,
        info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn,
    ) -> S3Result<(s3lite_services::cmd::objectLockState, (s3lite_time::Timestamp, s3lite_time::Timestamp))> {
        if !self.w.trust.replica {
            return Ok(Default::default());
        }
        let h = &self.w.shim.Header;
        let stamp = |name: &str| s3lite_time::Timestamp::parse_rfc3339(h.Get(name).trim()).unwrap_or_default();
        let source = (stamp(xhttp::SrvSourceObjectRetentionTimestamp), stamp(xhttp::SrvSourceObjectLegalHoldTimestamp));
        let version = self.w.shim.Form.Get(xhttp::VersionID).trim().to_string();
        let stored = crate::put_lock::stored(&self.w, info, !version.is_empty(), &version).await?;
        Ok((stored, source))
    }

    /// The object options (metadata incl. the sealed encryption metadata, compression flag, preconditions, checksum type).
    async fn options(&mut self) -> S3Result<Verdict> {
        self.metadata.extend(self.sse.drain());
        crypto::RemoveSensitiveEntries(&mut self.metadata);
        if !self.raw_ssec && isCompressible(&self.w.state.cfg, &self.w.shim.Header, &self.w.key) {
            let algorithm = s3lite_types::reloc::misc::compressionAlgorithmV2.to_string();
            self.metadata.insert(format!("{ReservedMetadataPrefix}compression"), algorithm);
        }
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        let built = putOptsFromReq(&self.w.state.buckets, &self.w.cx.ctx, &self.w.shim, target, Some(self.metadata.clone())).await;
        self.opts = built.map_err(|e| self.w.fail(&e))?;
        self.opts.UserDefined.extend(self.metadata.clone());
        self.tag_timestamp();
        let verdict = install(&self.w, &mut self.opts, Mode::Decrypt);
        self.want_checksum()?;
        Ok(verdict)
    }

    /// Completion orders the persisted tag state of the upload under the object lock.
    fn tag_timestamp(&mut self) {
        if self.opts.ReplicationRequest && !self.opts.ReplicationSourceTaggingTimestamp.is_zero() {
            let key = format!("{ReservedMetadataPrefixLower}{TaggingTimestamp}");
            let value = self.opts.ReplicationSourceTaggingTimestamp.to_rfc3339_nano();
            self.metadata.insert(key.clone(), value.clone());
            self.opts.UserDefined.insert(key, value);
        }
    }

    /// The checksum algorithm the client announced for the whole upload (`x-amz-checksum-algorithm`, `-type`).
    fn want_checksum(&mut self) -> S3Result<()> {
        let h = &self.w.shim.Header.to_header_map();
        if hash::GetContentChecksum(h).is_err() {
            return Err(from_code(ErrInvalidChecksum));
        }
        let kind = hash::NewChecksumHeader(h);
        if kind.Is(hash::ChecksumInvalid) {
            return Err(from_code(ErrInvalidChecksum));
        }
        if kind.IsSet() && !kind.Is(hash::ChecksumTrailing) {
            self.opts.WantChecksum = Some(hash::Checksum { Type: kind, ..Default::default() });
        }
        if let Some(wc) = self.opts.WantChecksum.as_mut() {
            wc.Type |= hash::ChecksumMultipart | hash::ChecksumIncludesMultipart;
        }
        Ok(())
    }
}

/// How long a completion may take before the reply switches to keep-alive whitespace (the headers of the reply are then
/// already gone: the version id and SSE headers of a slow completion are not sent, see the s3s gap note). The smoke suite
/// lowers it with `S3LITE_COMPLETE_KEEPALIVE_AFTER_MS` to exercise the keep-alive reply.
static FAST_COMPLETION: LazyLock<Duration> = LazyLock::new(|| {
    let ms = std::env::var("S3LITE_COMPLETE_KEEPALIVE_AFTER_MS").ok().and_then(|v| v.parse::<u64>().ok());
    Duration::from_millis(ms.unwrap_or(2000))
});

pub(crate) async fn complete(req: S3Request<CompleteMultipartUploadInput>) -> S3Result<S3Response<CompleteMultipartUploadOutput>> {
    let job = Complete::prepare(&req).await?;
    let mut task = tokio::spawn(job.execute());
    match tokio::time::timeout(*FAST_COMPLETION, &mut task).await {
        Ok(joined) => {
            let (out, sink) = joined.map_err(s3s::S3Error::internal_error)??;
            let mut resp = S3Response::new(out);
            sink.apply(&mut resp);
            Ok(resp)
        }
        Err(_) => Ok(S3Response::new(CompleteMultipartUploadOutput { future: Some(keep_alive(task)), ..Default::default() })),
    }
}

type Finished = S3Result<(CompleteMultipartUploadOutput, Sink)>;

/// The completion still running: the reply streams keep-alive whitespace until it resolves.
fn keep_alive(task: tokio::task::JoinHandle<Finished>) -> futures::future::BoxFuture<'static, S3Result<CompleteMultipartUploadOutput>> {
    Box::pin(async move { task.await.map_err(s3s::S3Error::internal_error)?.map(|(out, _headers)| out) })
}

struct Complete {
    w: Write,
    upload_id: String,
    parts: Vec<CompletePart>,
    opts: ObjectOptions,
    verdict: Verdict,
    sweeper: objSweeper,
}

impl Complete {
    async fn prepare(req: &S3Request<CompleteMultipartUploadInput>) -> S3Result<Complete> {
        let i = &req.input;
        let mut w = Write::open("CompleteMultipartUpload", req, &i.bucket, &i.key)?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let parts = parts_of(i)?;
        refuse_lock_headers(&w)?;
        let info = object_info_fn(&w);
        let none = s3lite_types::reloc::api_errors::ErrNone;
        let (_, _, _, err) = s3lite_services::cmd::checkPutObjectLockAllowed(
            &w.state.buckets, &w.cx.ctx, &w.shim, &w.bucket, &w.key, &info, none, none, w.trust.trusted,
        )
        .await;
        if err != none {
            return Err(from_code(err));
        }
        let (versioned, suspended) = versioning(&w).await;
        let sweeper = sweeper(&w, &info, (versioned, suspended)).await;
        let mut opts = completeMultipartOpts(&w.cx.ctx, &w.shim, &w.bucket, &w.key).map_err(|e| w.fail(&e))?;
        (opts.Versioned, opts.VersionSuspended) = (versioned, suspended);
        // a replicated completion carries the internal marker: the object layer re-orders its object lock under the write lock
        opts.ReplicaLockReconcile = w.trust.trusted;
        opts.UserDefined.insert("etag".to_string(), multipart_etag(&parts));
        let verdict = install(&w, &mut opts, Mode::Decrypt);
        Ok(Complete { w, upload_id: i.upload_id.clone(), parts, opts, verdict, sweeper })
    }

    /// The completion itself and everything that follows it: reply headers, replication, events, tier sweep.
    async fn execute(mut self) -> Finished {
        let upload = UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id);
        let done = self.w.cx.objects.CompleteMultipartUpload(&self.w.cx.ctx, upload, self.parts.clone(), self.opts.clone()).await;
        if let Some(refused) = self.verdict.lock().unwrap().take() {
            return Err(refused);
        }
        let oi = done.map_err(|e| self.w.fail(&e))?;
        self.opts.EncryptFn = oi.metadataEncryptFn(&self.w.state.cfg, &self.w.shim.Header).await.map_err(|e| self.w.fail(&e))?;
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        put_headers(&mut sink, &oi, &self.w).await;
        replicate(&self.w, &oi, oi.getMustReplicateOptions(replication::ObjectReplicationType, &self.opts)).await;
        self.count_replica(&oi);
        let out = self.output(&oi).await;
        announce(&self.w, event::ObjectCreatedCompleteMultipartUpload, "CompleteMultipartUpload", &oi, &mut sink).await;
        self.tier_follow_up(oi);
        Ok((out, sink))
    }

    fn count_replica(&self, oi: &ObjectInfo) {
        if isTrustedReplication(&self.w.cx.ctx) {
            let actual = oi.GetActualSize().unwrap_or(0);
            s3lite_services::cmd::currentReplicationStats(&self.w.state.repl).UpdateReplicaStat(&self.w.bucket, actual);
        }
    }

    async fn output(&self, oi: &ObjectInfo) -> CompleteMultipartUploadOutput {
        let domains = self.w.state.rt.domain_names.read().clone();
        let secure = self.w.state.rt.is_tls.load(Ordering::SeqCst);
        let location = getObjectLocation(&self.w.shim, secure, &domains, &self.w.bucket, &self.w.key);
        let mut out = CompleteMultipartUploadOutput {
            bucket: Some(self.w.bucket.clone()),
            key: Some(self.w.key.clone()),
            location: Some(location),
            e_tag: etag(&oi.ETag),
            ..Default::default()
        };
        let (checksums, _) = oi.decryptChecksums(&self.w.state.cfg, 0, &self.w.shim.Header).await;
        fill_checksums(&mut out, &checksums.unwrap_or_default());
        out
    }

    fn tier_follow_up(&mut self, oi: ObjectInfo) {
        let state = self.w.state;
        if state.tiers.tier_config_mgr.Empty() {
            return;
        }
        let sweeper = std::mem::replace(&mut self.sweeper, newObjSweeper("", ""));
        tokio::spawn(async move {
            enqueueTransitionImmediate(state, oi, lcEventSrc_s3CompleteMultipartUpload).await;
            sweeper.Sweep(&state.ilm);
        });
    }
}

/// The parts the client lists: at least one, strictly increasing by part number (gaps are fine, repeats are not).
fn parts_of(i: &CompleteMultipartUploadInput) -> S3Result<Vec<CompletePart>> {
    let listed: &[CompletedPart] = i.multipart_upload.as_ref().and_then(|m| m.parts.as_deref()).unwrap_or(&[]);
    if listed.is_empty() {
        return Err(from_code(ErrMissingPart));
    }
    let parts: Vec<CompletePart> = listed.iter().map(to_part).collect();
    if parts.windows(2).any(|w| w[0].PartNumber >= w[1].PartNumber) {
        return Err(from_code(ErrInvalidPartOrder));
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

/// Retention and governance headers do not belong to the completion; they must not reach the lock check.
fn refuse_lock_headers(w: &Write) -> S3Result<()> {
    let h = &w.shim.Header;
    if objectlock::IsObjectLockRequested(&h.to_header_map()) || objectlock::IsObjectLockGovernanceBypassSet(&h.to_header_map()) {
        return Err(from_code(ErrInvalidRequest));
    }
    Ok(())
}

async fn versioning(w: &Write) -> (bool, bool) {
    let sys = &w.state.buckets.bucket_versioning_sys;
    (sys.PrefixEnabled(&w.bucket, &w.key).await, sys.PrefixSuspended(&w.bucket, &w.key).await)
}

/// The sweeper that removes the tiered copy of the version the completion replaces.
async fn sweeper(w: &Write, info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn, state: (bool, bool)) -> objSweeper {
    let mut os = newObjSweeper(&w.bucket, &w.key);
    os.WithVersioning(state.0, state.1);
    if !w.state.tiers.tier_config_mgr.Empty()
        && let Ok(goi) = info(w.cx.ctx.clone(), w.bucket.clone(), w.key.clone(), os.GetOpts()).await
    {
        os.SetTransitionState(goi.TransitionedObject);
    }
    os
}

/// MD5 over the part digests plus `-N`, independent of encryption (what the object layer stores as the ETag).
fn multipart_etag(parts: &[CompletePart]) -> String {
    let tags: Vec<etagpkg::ETag> = parts.iter().filter_map(|p| etagpkg::Parse(&p.ETag).ok()).collect();
    etagpkg::Multipart(&tags).String()
}

fn fill_checksums(out: &mut CompleteMultipartUploadOutput, cs: &HashMap<String, String>) {
    let get = |t: hash::ChecksumType| cs.get(&t.String()).cloned();
    out.checksum_crc32 = get(hash::ChecksumCRC32);
    out.checksum_crc32c = get(hash::ChecksumCRC32C);
    out.checksum_sha1 = get(hash::ChecksumSHA1);
    out.checksum_sha256 = get(hash::ChecksumSHA256);
    out.checksum_crc64nvme = get(hash::ChecksumCRC64NVME);
    out.checksum_type = cs.get(xhttp::AmzChecksumType).filter(|v| !v.is_empty()).cloned().map(ChecksumType::from);
}

pub(crate) async fn abort(req: S3Request<AbortMultipartUploadInput>) -> S3Result<S3Response<AbortMultipartUploadOutput>> {
    let i = &req.input;
    let cx = crate::ctx::Cx::of("AbortMultipartUpload", &req, &i.bucket, &i.key)?;
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    // aborting an upload that is gone is not an error
    if let Err(e) = cx.objects.AbortMultipartUpload(&cx.ctx, upload, ObjectOptions::default()).await
        && s3lite_errkit::find::<_, s3lite_types::cmd::InvalidUploadID>(&e).is_none()
    {
        return Err(cx.fail(&e));
    }
    Ok(S3Response::with_status(AbortMultipartUploadOutput::default(), http::StatusCode::NO_CONTENT))
}
