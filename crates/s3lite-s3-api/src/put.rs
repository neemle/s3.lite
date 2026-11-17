//! PutObject: validation, authorization with the request tags, replication trust, default bucket encryption, the
//! compress/hash/encrypt reader chain, preconditions, object lock, replication scheduling, the write and its reply.
use crate::chain::{Chain, CloseGuard, IndexFn, index_fn};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put_enc;
use crate::put_pre::{install, Mode, Verdict};
use crate::put_reply::{announce, put_headers, replicate, stamp_request_id};
use crate::reply::{set_headers, Sink};
use crate::write::Write;
use futures::{StreamExt, TryStreamExt};
use s3lite_ports::cmd::object_api_interface::{GetObjectInfoFn, ObjectOptions};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_services::cmd::{
    AppState, extractMetadataFromReq, getMustReplicateOptions, isCompressible, isMaxObjectSize,
    isRawSSECReplica, isReplicaTrusted, mustGetUUIDBytes, newObjSweeper, newS2CompressReader, putOptsFromReq,
    objSweeper, ObjRef,
};
use s3lite_services::cmd::{enqueueTransitionImmediate, lcEventSrc_s3PutObject};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::config::storageclass;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag as etagpkg, event, hash, http as xhttp};
use s3lite_services::pkg::policy;
use s3lite_services::s3_client::pkg::tags;
use s3lite_services::vendor::net_http as nh;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ErrEntityTooLarge, ErrInvalidChecksum, ErrInvalidCopySource, ErrInvalidDigest, ErrInvalidStorageClass,
    ErrMissingContentLength, ErrNotImplemented,
};
use s3lite_types::reloc::readers::{NewPutObjReader, PutObjReader};
use s3s::dto::{PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::{S3Request, S3Response, S3Result, TrailingHeaders};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Below this size an object is stored as it is, whatever the compression settings say.
pub(crate) const MIN_COMPRESSIBLE_SIZE: i64 = 4096;

pub(crate) async fn put_object(req: S3Request<PutObjectInput>) -> S3Result<S3Response<PutObjectOutput>> {
    put_object_as(req, Origin::PUT).await
}

/// The API a write answers as: the name the request log and the audit record carry, and the event it announces.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub api: &'static str,
    pub event: event::Name,
}

impl Origin {
    pub(crate) const PUT: Origin = Origin { api: "PutObject", event: event::ObjectCreatedPut };
    /// A browser form upload: the same write, announced as ObjectCreated:Post.
    pub(crate) const POST: Origin = Origin { api: "PostPolicyBucket", event: event::ObjectCreatedPost };
}

pub(crate) async fn put_object_as(mut req: S3Request<PutObjectInput>, origin: Origin) -> S3Result<S3Response<PutObjectOutput>> {
    let mut job = Job::prepare(&req, origin).await?;
    let body = body_reader(req.input.body.take(), req.trailing_headers.clone(), job.trailers.clone());
    let mut pipe = job.pipeline(body)?;
    let verdict = job.preconditions();
    let info = object_info_fn(&job.w);
    job.object_lock(&info).await?;
    job.replication_state().await;
    let key = put_enc::encrypt(&job.w, &mut pipe, &mut job.metadata, &mut job.opts).await?;
    let sweeper = job.sweeper(&info).await;
    let oi = job.store(pipe, &verdict).await?;
    job.finish(oi, key, sweeper).await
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
    async fn prepare(req: &S3Request<PutObjectInput>, origin: Origin) -> S3Result<Job> {
        let (bucket, key) = (&req.input.bucket, &req.input.key);
        let mut w = Write::open(origin.api, req, bucket, key)?;
        if req.input.write_offset_bytes.is_some() {
            return Err(from_code(ErrNotImplemented)); // append writes are an S3 Express feature
        }
        let md5 = precheck(&w.shim)?;
        let size = checked_size(req.input.content_length)?;
        let mut metadata = metadata_of(&mut w)?;
        w.allowed(policy::PutObjectAction, metadata.get(xhttp::AmzObjectTagging).map(String::as_str)).await?;
        w.admit(size).await?;
        w.replica_metadata(&mut metadata)?;
        let raw_ssec = isRawSSECReplica(&w.shim.Header, w.trust.replica);
        if !raw_ssec {
            w.apply_default_encryption().await;
        }
        let trailers = trailer_slot();
        let opts = put_opts(&w, &mut metadata).await?;
        Ok(Job { origin, w, metadata, opts, raw_ssec, size, md5, trailers })
    }

    /// The body through the optional compressor and the hash reader that verifies size, MD5, SHA-256 and checksums.
    fn pipeline(&mut self, body: Box<dyn hash::AnyReader>) -> S3Result<Pipeline> {
        let input = Input { reader: body, size: self.size, actual: self.size, md5: self.md5.clone(), sha256: payload_sha256(self.w.state, &self.w.shim) };
        let (input, comp) = if self.compress() { compress(&self.w, input, &mut self.metadata, &self.trailers)? } else { (input, Compression::none()) };
        self.opts.IndexCB = comp.index;
        self.opts.WantChecksum = comp.checksum;
        let mode = HashMode { ignore_checksum_value: false, kms: crypto::S3KMS.IsRequested(&self.w.shim.Header.to_header_map()) };
        let hash = hashed(&self.w, input, mode, &self.trailers)?;
        if hash.Size() >= 0 {
            self.opts.WantChecksum = hash.Checksum();
        }
        let size = hash.Size();
        Ok(Pipeline { preader: NewPutObjReader(hash.clone()), hash, size, actual: self.size, _guard: comp.guard })
    }

    fn compress(&self) -> bool {
        !self.raw_ssec && isCompressible(&self.w.state.cfg, &self.w.shim.Header, &self.w.key) && self.size > MIN_COMPRESSIBLE_SIZE
    }

    /// If-Match / If-None-Match and the replica "already stored" check, evaluated by the object layer under its lock.
    fn preconditions(&mut self) -> Verdict {
        install(&self.w, &mut self.opts, Mode::PutObject)
    }

    /// Object lock headers against the bucket configuration and the stored version; replicated lock state is ordered.
    async fn object_lock(&mut self, info: &GetObjectInfoFn) -> S3Result<()> {
        let replica = isReplicaTrusted(&self.w.cx.ctx);
        let lock = crate::put_lock::check(&self.w, info, replica).await?;
        let version = self.opts.VersionID.clone();
        let stored = crate::put_lock::stored(&self.w, info, replica && !version.is_empty(), &version).await?;
        let (src_ret, src_hold) = (self.opts.ReplicationSourceRetentionTimestamp.clone(), self.opts.ReplicationSourceLegalholdTimestamp.clone());
        crate::put_lock::apply(&mut self.metadata, stored, replica, lock, (src_ret, src_hold));
        // the object layer re-runs the ordering against the version it reads under the write lock
        self.opts.ReplicaLockReconcile = replica && !version.is_empty();
        Ok(())
    }

    /// Stamps the pending replication state into the metadata when the replication rules select the object.
    async fn replication_state(&mut self) {
        let mopts = getMustReplicateOptions(&self.metadata, "", replication::StatusType(String::new()), replication::ObjectReplicationType, &self.opts);
        crate::put_lock::stamp_replication(&self.w, &mut self.metadata, mopts).await;
    }

    /// The sweeper that removes the tiered copy of the version this write replaces.
    async fn sweeper(&self, info: &GetObjectInfoFn) -> objSweeper {
        let mut os = newObjSweeper(&self.w.bucket, &self.w.key);
        os.WithVersioning(self.opts.Versioned, self.opts.VersionSuspended);
        if !self.w.state.tiers.tier_config_mgr.Empty()
            && let Ok(goi) = info(self.w.cx.ctx.clone(), self.w.bucket.clone(), self.w.key.clone(), os.GetOpts()).await
        {
            os.SetTransitionState(goi.TransitionedObject.clone());
        }
        os
    }

    async fn store(&mut self, pipe: Pipeline, verdict: &Verdict) -> S3Result<ObjectInfo> {
        for (k, v) in self.metadata.iter() {
            self.opts.UserDefined.insert(k.clone(), v.clone());
        }
        crypto::RemoveSensitiveEntries(&mut self.metadata);
        crypto::RemoveSensitiveEntries(&mut self.opts.UserDefined);
        let target = ObjectRef::new(&self.w.bucket, &self.w.key);
        let result = self.w.cx.objects.PutObject(&self.w.cx.ctx, target, pipe.preader, self.opts.clone()).await;
        if let Some(refused) = verdict.lock().unwrap().take() {
            return Err(refused);
        }
        result.map_err(|e| self.w.fail(&e))
    }

    async fn finish(self, oi: ObjectInfo, key: crypto::ObjectKey, sweeper: objSweeper) -> S3Result<S3Response<PutObjectOutput>> {
        let mut sink = Sink::default();
        stamp_request_id(&mut sink, &self.w);
        let mut shown = oi.clone();
        put_enc::echo(&self.w, &mut shown, &key, sink.writer());
        let mopts = getMustReplicateOptions(&self.metadata, "", replication::StatusType(String::new()), replication::ObjectReplicationType, &self.opts);
        replicate(&self.w, &shown, mopts).await;
        put_headers(&mut sink, &shown, &self.w).await;
        announce(&self.w, self.origin.event, self.origin.api, &shown, &mut sink).await;
        let trailer = self.trailers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        set_headers(sink.writer(), |h| hash::TransferChecksumHeader(h, &self.w.shim.Header.to_header_map(), Some(&trailer)));
        self.after_write(&oi, sweeper);
        let mut resp = S3Response::new(PutObjectOutput { e_tag: etag(&shown.ETag), ..Default::default() });
        sink.apply(&mut resp);
        Ok(resp)
    }

    /// Replica statistics and the tiering follow-ups: transition the new version when eligible, drop the replaced copy.
    fn after_write(&self, oi: &ObjectInfo, sweeper: objSweeper) {
        if self.w.trust.replica {
            s3lite_services::cmd::currentReplicationStats(&self.w.state.repl).UpdateReplicaStat(&self.w.bucket, self.size);
        }
        if !self.w.state.tiers.tier_config_mgr.Empty() {
            let (state, oi) = (self.w.state, oi.clone());
            tokio::spawn(async move {
                enqueueTransitionImmediate(state, oi, lcEventSrc_s3PutObject).await;
                sweeper.Sweep(&state.ilm);
            });
        }
    }
}

/// Copy-source, storage class and Content-MD5 are rejected before anything is read; returns the declared MD5 (hex).
fn precheck(shim: &nh::Request) -> S3Result<String> {
    if shim.Header.contains_key(xhttp::AmzCopySource) {
        return Err(from_code(ErrInvalidCopySource));
    }
    let class = shim.Header.Get(xhttp::AmzStorageClass);
    if !class.is_empty() && !storageclass::IsValid(&class) {
        return Err(from_code(ErrInvalidStorageClass));
    }
    etagpkg::FromContentMD5(&shim.Header.to_header_map()).map(|e| e.String()).map_err(|_| from_code(ErrInvalidDigest))
}

pub(crate) fn checked_size(content_length: Option<i64>) -> S3Result<i64> {
    let size = content_length.filter(|s| *s >= 0).ok_or_else(|| from_code(ErrMissingContentLength))?;
    if isMaxObjectSize(size) {
        return Err(from_code(ErrEntityTooLarge));
    }
    Ok(size)
}

/// The user metadata and system headers to store; the object tagging header must hold valid tags.
pub(crate) fn metadata_of(w: &mut Write) -> S3Result<HashMap<String, String>> {
    let metadata = extractMetadataFromReq(&w.cx.ctx, &mut w.shim).map_err(|e| w.fail(&e))?;
    let tagging = metadata.get(xhttp::AmzObjectTagging).cloned().unwrap_or_default();
    if !tagging.is_empty() {
        tags::ParseObjectTags(&tagging).map_err(|e| w.fail(&e))?;
    }
    Ok(metadata)
}

async fn put_opts(w: &Write, metadata: &mut HashMap<String, String>) -> S3Result<ObjectOptions> {
    let target = ObjRef { bucket: &w.bucket, object: &w.key };
    let opts = putOptsFromReq(&w.state.buckets, &w.cx.ctx, &w.shim, target, Some(metadata.clone())).await.map_err(|e| w.fail(&e))?;
    if opts.ReplicationRequest && !opts.ReplicationSourceTaggingTimestamp.is_zero() {
        let key = format!("{}{}", s3lite_types::reloc::reserved::ReservedMetadataPrefixLower, s3lite_types::reloc::replication::TaggingTimestamp);
        metadata.insert(key, opts.ReplicationSourceTaggingTimestamp.to_rfc3339_nano());
    }
    Ok(opts)
}

/// The object layer's `GetObjectInfo` as the callback the lock and sweep helpers take.
pub(crate) fn object_info_fn(w: &Write) -> GetObjectInfoFn {
    let objects = w.cx.objects.clone();
    Arc::new(move |ctx, bucket, object, opts| {
        let objects = objects.clone();
        Box::pin(async move { objects.GetObjectInfo(&ctx, &bucket, &object, opts).await })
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
fn compress(w: &Write, input: Input, metadata: &mut HashMap<String, String>, trailers: &Trailers) -> S3Result<(Input, Compression)> {
    let prefix = s3lite_types::reloc::reserved::ReservedMetadataPrefix;
    metadata.insert(format!("{prefix}compression"), s3lite_types::reloc::misc::compressionAlgorithmV2.to_string());
    metadata.insert(format!("{prefix}actual-size"), input.size.to_string());
    let actual = hash::NewReader(&w.cx.ctx, input.reader, input.size, &input.md5, &input.sha256, input.actual).map_err(|e| w.fail(&e))?;
    actual.AddChecksum(&w.shim.Header.to_header_map(), Some(trailers.clone()), false).map_err(|_| from_code(ErrInvalidChecksum))?;
    Ok(compressed(w, Arc::new(actual), input.size))
}

/// The compressor over the verified plaintext reader; what it hands on is of unknown size.
pub(crate) fn compressed(w: &Write, actual: Arc<hash::Reader>, size: i64) -> (Input, Compression) {
    let checksum = actual.Checksum();
    let wants_encryption = crypto::Requested(&w.shim.Header.to_header_map());
    let (s2c, cb) = newS2CompressReader(Box::new(hash::ArcReaderIo(actual.clone())), size, wants_encryption);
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
pub(crate) fn hashed(w: &Write, input: Input, mode: HashMode, trailers: &Trailers) -> S3Result<Arc<hash::Reader>> {
    let opts = hash::Options {
        Size: input.size,
        MD5Hex: input.md5,
        SHA256Hex: input.sha256,
        ActualSize: input.actual,
        ForceMD5: force_md5(w.state, &w.shim.Header, mode.kms),
        ..Default::default()
    };
    let reader = hash::NewReaderWithOpts(&w.cx.ctx, input.reader, opts).map_err(|e| w.fail(&e))?;
    if input.size >= 0 || mode.ignore_checksum_value {
        reader.AddChecksum(&w.shim.Header.to_header_map(), Some(trailers.clone()), mode.ignore_checksum_value).map_err(|_| from_code(ErrInvalidChecksum))?;
    }
    Ok(Arc::new(reader))
}

/// A random UUID replaces the MD5 ETag for SSE-KMS and SSE-C requests (and outside strict S3 compatibility) unless the
/// client asked for MD5 verification.
fn force_md5(state: &AppState, h: &nh::Header, kms: bool) -> Vec<u8> {
    let random = kms || crypto::SSEC.IsRequested(&h.to_header_map()) || !state.rt.server_ctxt.read().StrictS3Compat;
    if !etagpkg::ContentMD5Requested(&h.to_header_map()) && random { mustGetUUIDBytes() } else { Vec::new() }
}

/// The SHA-256 of the empty body, which broken clients declare for a body they send.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The SHA-256 the client declared for the payload (the query of a presigned request first, then the header); none when it
/// declared none, an unsigned or a streaming payload (s3s verifies the chunk signatures itself), or the hash of the empty
/// body with a body, which a deployment without strict S3 compatibility lets pass.
pub(crate) fn payload_sha256(state: &AppState, shim: &nh::Request) -> String {
    let queried = shim.Form.contains_key("X-Amz-Credential").then(|| shim.Form.Get("X-Amz-Content-Sha256")).filter(|v| !v.is_empty());
    let declared = queried.unwrap_or_else(|| shim.Header.Get("X-Amz-Content-Sha256"));
    let broken_client = declared == EMPTY_SHA256 && shim.ContentLength > 0 && !state.rt.server_ctxt.read().StrictS3Compat;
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
    let Some(headers) = trailing.and_then(|t| t.take()) else { return };
    let mut dst = slot.lock().unwrap();
    for (k, v) in headers.iter() {
        dst.append(k.clone(), v.clone());
    }
}
