//! PutObject: validation, authorization with the request tags, replication trust, default bucket encryption, the
//! compress/hash/encrypt reader chain, preconditions, object lock, replication scheduling, the write and its reply.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::ReqHead;
use http::HeaderMap;
use crate::chain::{Chain, CloseGuard, IndexFn, index_fn};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put_enc;
use crate::put_pre::{install, Mode, Verdict};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::Sink;
use crate::write::Write;
use futures::{StreamExt, TryStreamExt};
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::cmd::{
    extract_metadata_from_req, get_must_replicate_options, is_compressible, is_max_object_size,
    is_raw_ssec_replica, is_replica_trusted, must_get_uuid_bytes, new_obj_sweeper, new_s2_compress_reader, put_opts_from_req,
    ObjSweeper, ObjRef,
};
use s3lite_services::cmd::{enqueue_transition_immediate, LC_EVENT_SRC_S3_PUT_OBJECT};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag as etagpkg, event, hash, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_INVALID_CHECKSUM, ERR_INVALID_COPY_SOURCE, ERR_INVALID_DIGEST, ERR_INVALID_STORAGE_CLASS,
    ERR_MISSING_CONTENT_LENGTH, ERR_NOT_IMPLEMENTED,
};
use s3lite_types::reloc::readers::{new_put_obj_reader, PutObjReader};
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Below this size an object is stored as it is, whatever the compression settings say.
pub(crate) const MIN_COMPRESSIBLE_SIZE: i64 = 4096;

pub(crate) async fn put_object(request: S3Request<PutObjectInput>) -> S3Result<S3Response<PutObjectOutput>> {
    put_object_as(request, Origin::PUT).await
}

/// The API a write answers as: the name the request log and the audit record carry, and the event it announces.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub api: &'static str,
    pub event: event::Name,
}

impl Origin {
    pub(crate) const PUT: Origin = Origin { api: "PutObject", event: event::OBJECT_CREATED_PUT };
    /// A browser form upload: the same write, announced as ObjectCreated:Post.
    pub(crate) const POST: Origin = Origin { api: "PostPolicyBucket", event: event::OBJECT_CREATED_POST };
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

/// The streams of the stored object: what the object layer reads, and what it reports back to the client.
pub(crate) struct Pipeline {
    pub hash: Arc<hash::Reader>,
    pub preader: PutObjReader,
    pub size: i64,
    pub actual: i64,
    pub _guard: CloseGuard,
}

struct Job {
    origin: Origin,
    w: Write,
    metadata: HashMap<String, String>,
    opts: ObjectOptions,
    raw_ssec: bool,
    size: i64,
    md5: String,
    trailers: Trailers,
}

impl Job {
    async fn prepare(request: &S3Request<PutObjectInput>, origin: Origin) -> S3Result<Job> {
        let (bucket, key) = (&request.input.bucket, &request.input.key);
        let mut w = Write::open(request, bucket, key)?;
        if request.input.write_offset_bytes.is_some() {
            return Err(from_code(ERR_NOT_IMPLEMENTED)); // append writes are an S3 Express feature
        }
        let md5 = precheck(&w.head)?;
        let size = checked_size(request.input.content_length)?;
        let mut metadata = metadata_of(&mut w)?;
        w.allowed(policy::PUT_OBJECT_ACTION, metadata.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str)).await?;
        w.admit(size).await?;
        w.replica_metadata(&mut metadata)?;
        let raw_ssec = is_raw_ssec_replica(&w.head.headers, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let trailers = trailer_slot();
        let options = put_opts(&w, &mut metadata).await?;
        Ok(Job { origin, w, metadata, opts: options, raw_ssec, size, md5, trailers })
    }

    /// The body through the optional compressor and the hash reader that verifies size, MD5, SHA-256 and checksums.
    fn pipeline(&mut self, body: Box<dyn hash::AnyReader>) -> S3Result<Pipeline> {
        let input = Input { reader: body, size: self.size, actual: self.size, md5: self.md5.clone(), sha256: payload_sha256(HostPorts::of(self.w.state), &self.w.head) };
        let (input, comp) = if self.compress() { compress(&self.w, input, &mut self.metadata, &self.trailers)? } else { (input, Compression::none()) };
        self.opts.index_cb = comp.index;
        self.opts.want_checksum = comp.checksum;
        let mode = HashMode { ignore_checksum_value: false, kms: crypto::S3KMS.is_requested(&self.w.head.headers) };
        let hash = hashed(&self.w, input, mode, &self.trailers)?;
        if hash.size() >= 0 {
            self.opts.want_checksum = hash.checksum();
        }
        let size = hash.size();
        Ok(Pipeline { preader: new_put_obj_reader(hash.clone()), hash, size, actual: self.size, _guard: comp.guard })
    }

    fn compress(&self) -> bool {
        !self.raw_ssec && is_compressible(HostPorts::of(self.w.state), &self.w.head.headers, &self.w.key) && self.size > MIN_COMPRESSIBLE_SIZE
    }

    /// If-Match / If-None-Match and the replica "already stored" check, evaluated by the object layer under its lock.
    fn preconditions(&mut self) -> Verdict {
        install(&self.w, &mut self.opts, Mode::PutObject)
    }

    /// Object lock headers against the bucket configuration and the stored version; replicated lock state is ordered.
    async fn object_lock(&mut self, info: &GetObjectInfoFn) -> S3Result<()> {
        let replica = is_replica_trusted(&self.w.cx.ctx);
        let lock = crate::put_lock::check(&self.w, info, replica).await?;
        let version = self.opts.version_id.clone();
        let stored = crate::put_lock::stored(&self.w, info, replica && !version.is_empty(), &version).await?;
        let (src_ret, src_hold) = (self.opts.replication_source_retention_timestamp.clone(), self.opts.replication_source_legalhold_timestamp.clone());
        crate::put_lock::apply(&mut self.metadata, stored, replica, lock, (src_ret, src_hold));
        // the object layer re-runs the ordering against the version it reads under the write lock
        self.opts.replica_lock_reconcile = replica && !version.is_empty();
        Ok(())
    }

    /// Stamps the pending replication state into the metadata when the replication rules select the object.
    async fn replication_state(&mut self) {
        let mopts = get_must_replicate_options(&self.metadata, "", replication::StatusType(String::new()), replication::OBJECT_REPLICATION_TYPE, &self.opts);
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
    }

    /// The sweeper that removes the tiered copy of the version this write replaces.
    async fn sweeper(&self, info: &GetObjectInfoFn) -> ObjSweeper {
        let mut os = new_obj_sweeper(&self.w.bucket, &self.w.key);
        os.with_versioning(self.opts.versioned, self.opts.version_suspended);
        if !self.w.state.tiers.tier_config_mgr.empty()
            && let Ok(goi) = info(self.w.cx.ctx.clone(), self.w.bucket.clone(), self.w.key.clone(), os.get_opts()).await
        {
            os.set_transition_state(goi.transitioned_object.clone());
        }
        os
    }

    async fn store(&mut self, pipe: Pipeline, verdict: &Verdict) -> S3Result<ObjectInfo> {
        for (k, value) in self.metadata.iter() {
            self.opts.user_defined.insert(k.clone(), value.clone());
        }
        crypto::remove_sensitive_entries(&mut self.metadata);
        crypto::remove_sensitive_entries(&mut self.opts.user_defined);
        let target = ObjectRef::new(&self.w.bucket, &self.w.key);
        let result = self.w.cx.objects.put_object(&self.w.cx.ctx, target, pipe.preader, self.opts.clone()).await;
        if let Some(refused) = verdict.lock().unwrap().take() {
            return Err(refused);
        }
        result.map_err(|error| self.w.fail(&error))
    }

    async fn finish(self, oi: ObjectInfo, key: crypto::ObjectKey, sweeper: ObjSweeper) -> S3Result<S3Response<PutObjectOutput>> {
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        let mut shown = oi.clone();
        put_enc::echo(&self.w, &mut shown, &key, &mut sink.headers);
        let mopts = get_must_replicate_options(&self.metadata, "", replication::StatusType(String::new()), replication::OBJECT_REPLICATION_TYPE, &self.opts);
        replicate(&self.w, &shown, mopts).await;
        put_headers(&mut sink, &shown, &self.w).await;
        announce(&self.w, self.origin.event, self.origin.api, &shown, &mut sink).await;
        let trailer = self.trailers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        { let headers = &mut sink.headers; hash::transfer_checksum_header(headers, &self.w.head.headers, Some(&trailer)); }
        self.after_write(&oi, sweeper);
        let mut response = S3Response::new(PutObjectOutput { e_tag: etag(&shown.e_tag), ..Default::default() });
        sink.apply(&mut response);
        Ok(response)
    }

    /// Replica statistics and the tiering follow-ups: transition the new version when eligible, drop the replaced copy.
    fn after_write(&self, oi: &ObjectInfo, sweeper: ObjSweeper) {
        if self.w.trust.replica {
            s3lite_services::cmd::current_replication_stats(&self.w.state.repl).update_replica_stat(&self.w.bucket, self.size);
        }
        if !self.w.state.tiers.tier_config_mgr.empty() {
            let (state, oi) = (self.w.state, oi.clone());
            tokio::spawn(async move {
                enqueue_transition_immediate(&state.ilm, oi, LC_EVENT_SRC_S3_PUT_OBJECT).await;
                sweeper.sweep(&state.ilm);
            });
        }
    }
}

/// Copy-source, storage class and Content-MD5 are rejected before anything is read; returns the declared MD5 (hex).
fn precheck(head: &ReqHead) -> S3Result<String> {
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

async fn put_opts(writer: &Write, metadata: &mut HashMap<String, String>) -> S3Result<ObjectOptions> {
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

/// The reader inputs of the write: the body and what the client declared about it.
pub(crate) struct Input {
    pub reader: Box<dyn hash::AnyReader>,
    pub size: i64,
    pub actual: i64,
    pub md5: String,
    pub sha256: String,
}

/// What the compressor stage adds to the options.
pub(crate) struct Compression {
    pub index: Option<IndexFn>,
    pub checksum: Option<hash::Checksum>,
    pub guard: CloseGuard,
}

impl Compression {
    pub(crate) fn none() -> Compression {
        Compression { index: None, checksum: None, guard: CloseGuard(None) }
    }
}

/// Compresses the body; the client's bytes (size, MD5, checksum) are verified before the compressor sees them.
fn compress(writer: &Write, input: Input, metadata: &mut HashMap<String, String>, trailers: &Trailers) -> S3Result<(Input, Compression)> {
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

/// How the hash reader of the stored stream is set up beyond the size and digests.
#[derive(Clone, Copy)]
pub(crate) struct HashMode {
    /// A client checksum is only registered, not verified (the stream is of unknown size, e.g. compressed parts).
    pub ignore_checksum_value: bool,
    /// The write belongs to an SSE-KMS object: a random ETag stands for the MD5.
    pub kms: bool,
}

/// The hash reader of the stored stream (a UUID stands for the MD5 where the content hash is not an ETag).
pub(crate) fn hashed(writer: &Write, input: Input, mode: HashMode, trailers: &Trailers) -> S3Result<Arc<hash::Reader>> {
    let opts = hash::Options {
        size: input.size,
        md5_hex: input.md5,
        sha256_hex: input.sha256,
        actual_size: input.actual,
        force_md5: force_md5(HostPorts::of(writer.state), &writer.head.headers, mode.kms),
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

/// The SHA-256 of the empty body, which broken clients declare for a body they send.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The SHA-256 the client declared for the payload (the query of a presigned request first, then the header); none when it
/// declared none, an unsigned or a streaming payload (s3s verifies the chunk signatures itself), or the hash of the empty
/// body with a body, which a deployment without strict S3 compatibility lets pass.
pub(crate) fn payload_sha256(rt: HostPorts<'_>, head: &ReqHead) -> String {
    let queried = head.form().contains_key("X-Amz-Credential").then(|| head.form().get_value("X-Amz-Content-Sha256")).filter(|value| !value.is_empty());
    let declared = queried.unwrap_or_else(|| head.value("X-Amz-Content-Sha256"));
    let broken_client = declared == EMPTY_SHA256 && head.content_length > 0 && !rt.options.server_ctxt().strict_s3_compat;
    if declared.starts_with("STREAMING-") || declared == "UNSIGNED-PAYLOAD" || broken_client { String::new() } else { declared }
}

/// The trailer header map the hash reader reads the trailing checksum from once the body is consumed.
pub(crate) type Trailers = Arc<Mutex<http::HeaderMap>>;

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
