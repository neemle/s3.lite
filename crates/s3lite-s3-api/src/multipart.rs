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
    complete_multipart_opts, enqueue_transition_immediate, get_must_replicate_options, get_object_location, is_compressible,
    is_raw_ssec_replica, is_trusted_replication, LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD, new_obj_sweeper, ObjSweeper, put_opts_from_req,
    set_encryption_metadata, ObjRef, ObjectInfoMetaCrypt, ObjectInfoMustReplicate,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::{crypto, etag as etagpkg, event, hash, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_types::cmd::{CompletePart, ObjectInfo};
use s3lite_types::reloc::api_errors::{
    ERR_INVALID_CHECKSUM, ERR_INVALID_PART_ORDER, ERR_INVALID_REQUEST, ERR_INVALID_STORAGE_CLASS, ERR_MISSING_PART,
};
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3s::dto::{
    AbortMultipartUploadInput, AbortMultipartUploadOutput, ChecksumAlgorithm, ChecksumType, CompleteMultipartUploadInput,
    CompleteMultipartUploadOutput, CompletedPart, CreateMultipartUploadInput, CreateMultipartUploadOutput,
};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::LazyLock;
use std::time::Duration;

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
    async fn prepare(request: &S3Request<CreateMultipartUploadInput>) -> S3Result<Init> {
        let i = &request.input;
        let mut w = Write::open("NewMultipartUpload", request, &i.bucket, &i.key)?;
        let (tags, present) = s3lite_services::cmd::get_request_header_or_query_value(&w.head, xhttp::AMZ_OBJECT_TAGGING);
        w.allowed(policy::PUT_OBJECT_ACTION, present.then_some(tags.as_str())).await?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let raw_ssec = is_raw_ssec_replica(&w.head.headers, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let class = w.head.value(xhttp::AMZ_STORAGE_CLASS);
        if !class.is_empty() && !storageclass::is_valid(&class) {
            return Err(from_code(ERR_INVALID_STORAGE_CLASS));
        }
        Ok(Init { w, raw_ssec, metadata: HashMap::new(), sse: HashMap::new(), opts: ObjectOptions::default() })
    }

    /// The encryption metadata of the upload (sealed key, algorithm); the parts and the completion read it back.
    async fn encryption(&mut self) -> S3Result<()> {
        if !crypto::requested(&self.w.head.headers) {
            return Ok(());
        }
        put_enc::check_combination(&self.w)?;
        if !self.raw_ssec {
            set_encryption_metadata(&self.w.state.cfg, &self.w.head, &self.w.bucket, &self.w.key, &mut self.sse).await.map_err(|error| self.w.fail(&error))?;
        }
        // completion has to know the object was written as a multipart upload
        self.sse.insert(format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"), String::new());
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
        let mopts = get_must_replicate_options(&self.metadata, "", Default::default(), replication::OBJECT_REPLICATION_TYPE, &ObjectOptions::default());
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
        Ok(())
    }

    /// For a trusted replica: the lock state stored on the addressed version and the source timestamps that order the update.
    async fn replica_lock_inputs(
        &self,
        info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn,
    ) -> S3Result<(s3lite_services::cmd::ObjectLockState, (s3lite_time::Timestamp, s3lite_time::Timestamp))> {
        if !self.w.trust.replica {
            return Ok(Default::default());
        }
        let headers = &self.w.head.headers;
        let stamp = |name: &str| s3lite_time::Timestamp::parse_rfc3339(xhttp::hdr::get(headers, name).trim()).unwrap_or_default();
        let source = (stamp(xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP), stamp(xhttp::SRV_SOURCE_OBJECT_LEGAL_HOLD_TIMESTAMP));
        let version = self.w.head.form().get_value(xhttp::VERSION_ID).trim().to_string();
        let stored = crate::put_lock::stored(&self.w, info, !version.is_empty(), &version).await?;
        Ok((stored, source))
    }

    /// The object options (metadata incl. the sealed encryption metadata, compression flag, preconditions, checksum type).
    async fn options(&mut self) -> S3Result<Verdict> {
        self.metadata.extend(self.sse.drain());
        crypto::remove_sensitive_entries(&mut self.metadata);
        if !self.raw_ssec && is_compressible(&self.w.state.cfg, &self.w.head.headers, &self.w.key) {
            let algorithm = s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.to_string();
            self.metadata.insert(format!("{RESERVED_METADATA_PREFIX}compression"), algorithm);
        }
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        let built = put_opts_from_req(&self.w.state.buckets, &self.w.cx.ctx, &self.w.head, target, Some(self.metadata.clone())).await;
        self.opts = built.map_err(|error| self.w.fail(&error))?;
        self.opts.user_defined.extend(self.metadata.clone());
        self.tag_timestamp();
        let verdict = install(&self.w, &mut self.opts, Mode::Decrypt);
        self.want_checksum()?;
        Ok(verdict)
    }

    /// Completion orders the persisted tag state of the upload under the object lock.
    fn tag_timestamp(&mut self) {
        if self.opts.replication_request && !self.opts.replication_source_tagging_timestamp.is_zero() {
            let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
            let value = self.opts.replication_source_tagging_timestamp.to_rfc3339_nano();
            self.metadata.insert(key.clone(), value.clone());
            self.opts.user_defined.insert(key, value);
        }
    }

    /// The checksum algorithm the client announced for the whole upload (`x-amz-checksum-algorithm`, `-type`).
    fn want_checksum(&mut self) -> S3Result<()> {
        let headers = &self.w.head.headers;
        if hash::get_content_checksum(headers).is_err() {
            return Err(from_code(ERR_INVALID_CHECKSUM));
        }
        let kind = hash::new_checksum_header(headers);
        if kind.is(hash::CHECKSUM_INVALID) {
            return Err(from_code(ERR_INVALID_CHECKSUM));
        }
        if kind.is_set() && !kind.is(hash::CHECKSUM_TRAILING) {
            self.opts.want_checksum = Some(hash::Checksum { type_: kind, ..Default::default() });
        }
        if let Some(wc) = self.opts.want_checksum.as_mut() {
            wc.type_ |= hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        }
        Ok(())
    }
}

/// How long a completion may take before the reply switches to keep-alive whitespace (the headers of the reply are then
/// already gone: the version id and SSE headers of a slow completion are not sent, see the s3s gap note). The smoke suite
/// lowers it with `S3LITE_COMPLETE_KEEPALIVE_AFTER_MS` to exercise the keep-alive reply.
static FAST_COMPLETION: LazyLock<Duration> = LazyLock::new(|| {
    let ms = std::env::var("S3LITE_COMPLETE_KEEPALIVE_AFTER_MS").ok().and_then(|text| text.parse::<u64>().ok());
    Duration::from_millis(ms.unwrap_or(2000))
});

pub(crate) async fn complete(request: S3Request<CompleteMultipartUploadInput>) -> S3Result<S3Response<CompleteMultipartUploadOutput>> {
    let job = Complete::prepare(&request).await?;
    let mut task = tokio::spawn(job.execute());
    match tokio::time::timeout(*FAST_COMPLETION, &mut task).await {
        Ok(joined) => {
            let (out, sink) = joined.map_err(s3s::S3Error::internal_error)??;
            let mut response = S3Response::new(out);
            sink.apply(&mut response);
            Ok(response)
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
    sweeper: ObjSweeper,
}

impl Complete {
    async fn prepare(request: &S3Request<CompleteMultipartUploadInput>) -> S3Result<Complete> {
        let i = &request.input;
        let mut w = Write::open("CompleteMultipartUpload", request, &i.bucket, &i.key)?;
        w.evaluate_trust().await?;
        w.apply_trust();
        let parts = parts_of(i)?;
        refuse_lock_headers(&w)?;
        let info = object_info_fn(&w);
        let none = s3lite_types::reloc::api_errors::ERR_NONE;
        let check = s3lite_services::cmd::PutLockCheck {
            buckets: &w.state.buckets,
            ctx: &w.cx.ctx,
            request_head: &w.head,
            bucket: &w.bucket,
            object: &w.key,
            get_object_info_fn: &info,
            retention_perm_err: none,
            legal_hold_perm_err: none,
            replica_trusted: w.trust.trusted,
        };
        check.run().await.map_err(from_code)?;
        let (versioned, suspended) = versioning(&w).await;
        let sweeper = sweeper(&w, &info, (versioned, suspended)).await;
        let mut options = complete_multipart_opts(&w.cx.ctx, &w.head, &w.bucket, &w.key).map_err(|error| w.fail(&error))?;
        (options.versioned, options.version_suspended) = (versioned, suspended);
        // a replicated completion carries the internal marker: the object layer re-orders its object lock under the write lock
        options.replica_lock_reconcile = w.trust.trusted;
        options.user_defined.insert("etag".to_string(), multipart_etag(&parts));
        let verdict = install(&w, &mut options, Mode::Decrypt);
        Ok(Complete { w, upload_id: i.upload_id.clone(), parts, opts: options, verdict, sweeper })
    }

    /// The completion itself and everything that follows it: reply headers, replication, events, tier sweep.
    async fn execute(mut self) -> Finished {
        let upload = UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id);
        let done = self.w.cx.objects.complete_multipart_upload(&self.w.cx.ctx, upload, self.parts.clone(), self.opts.clone()).await;
        if let Some(refused) = self.verdict.lock().unwrap().take() {
            return Err(refused);
        }
        let object_info = done.map_err(|error| self.w.fail(&error))?;
        self.opts.encrypt_fn = object_info.metadata_encrypt_fn(&self.w.state.cfg, &self.w.head.headers).await.map_err(|error| self.w.fail(&error))?;
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        put_headers(&mut sink, &object_info, &self.w).await;
        replicate(&self.w, &object_info, object_info.get_must_replicate_options(replication::OBJECT_REPLICATION_TYPE, &self.opts)).await;
        self.count_replica(&object_info);
        let out = self.output(&object_info).await;
        announce(&self.w, event::OBJECT_CREATED_COMPLETE_MULTIPART_UPLOAD, "CompleteMultipartUpload", &object_info, &mut sink).await;
        self.tier_follow_up(object_info);
        Ok((out, sink))
    }

    fn count_replica(&self, oi: &ObjectInfo) {
        if is_trusted_replication(&self.w.cx.ctx) {
            let actual = oi.get_actual_size().unwrap_or(0);
            s3lite_services::cmd::current_replication_stats(&self.w.state.repl).update_replica_stat(&self.w.bucket, actual);
        }
    }

    async fn output(&self, oi: &ObjectInfo) -> CompleteMultipartUploadOutput {
        let domains = self.w.state.rt.domain_names.read().clone();
        let secure = self.w.state.rt.is_tls.load(Ordering::SeqCst);
        let location = get_object_location(&self.w.head, secure, &domains, &self.w.bucket, &self.w.key);
        let mut out = CompleteMultipartUploadOutput {
            bucket: Some(self.w.bucket.clone()),
            key: Some(self.w.key.clone()),
            location: Some(location),
            e_tag: etag(&oi.e_tag),
            ..Default::default()
        };
        let (checksums, _) = oi.decrypt_checksums(&self.w.state.cfg, 0, &self.w.head.headers).await;
        fill_checksums(&mut out, &checksums.unwrap_or_default());
        out
    }

    fn tier_follow_up(&mut self, oi: ObjectInfo) {
        let state = self.w.state;
        if state.tiers.tier_config_mgr.empty() {
            return;
        }
        let sweeper = std::mem::replace(&mut self.sweeper, new_obj_sweeper("", ""));
        tokio::spawn(async move {
            enqueue_transition_immediate(state, oi, LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD).await;
            sweeper.sweep(&state.ilm);
        });
    }
}

/// The parts the client lists: at least one, strictly increasing by part number (gaps are fine, repeats are not).
fn parts_of(i: &CompleteMultipartUploadInput) -> S3Result<Vec<CompletePart>> {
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
fn refuse_lock_headers(writer: &Write) -> S3Result<()> {
    let headers = &writer.head.headers;
    if objectlock::is_object_lock_requested(headers) || objectlock::is_object_lock_governance_bypass_set(headers) {
        return Err(from_code(ERR_INVALID_REQUEST));
    }
    Ok(())
}

async fn versioning(writer: &Write) -> (bool, bool) {
    let sys = &writer.state.buckets.bucket_versioning_sys;
    (sys.prefix_enabled(&writer.bucket, &writer.key).await, sys.prefix_suspended(&writer.bucket, &writer.key).await)
}

/// The sweeper that removes the tiered copy of the version the completion replaces.
async fn sweeper(writer: &Write, info: &s3lite_ports::cmd::object_api_interface::GetObjectInfoFn, state: (bool, bool)) -> ObjSweeper {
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
fn multipart_etag(parts: &[CompletePart]) -> String {
    let tags: Vec<etagpkg::ETag> = parts.iter().filter_map(|part| etagpkg::parse_text(&part.e_tag).ok()).collect();
    etagpkg::multipart(&tags).string()
}

fn fill_checksums(out: &mut CompleteMultipartUploadOutput, cs: &HashMap<String, String>) {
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
    let context = crate::ctx::Cx::of("AbortMultipartUpload", &request, &i.bucket, &i.key)?;
    let upload = UploadRef::new(&i.bucket, &i.key, &i.upload_id);
    // aborting an upload that is gone is not an error
    if let Err(error) = context.objects.abort_multipart_upload(&context.ctx, upload, ObjectOptions::default()).await
        && s3lite_errkit::find::<_, s3lite_types::cmd::InvalidUploadID>(&error).is_none()
    {
        return Err(context.fail(&error));
    }
    Ok(S3Response::with_status(AbortMultipartUploadOutput::default(), http::StatusCode::NO_CONTENT))
}
