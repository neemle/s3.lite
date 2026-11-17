//! UploadPart: one part of a multipart upload through the same compress / hash / encrypt chain as PutObject. The upload
//! decides the treatment (its metadata says whether the object is compressed or encrypted); the client may only add the
//! SSE-C key.
use crate::chain::{ArcHashRead, Chain};
use crate::convert::etag;
use crate::errors::from_code;
use crate::put::{body_reader, checked_size, hashed, payload_sha256, trailer_slot, HashMode, Input, Pipeline, Trailers};
use crate::put::{compressed, Compression};
use crate::put_enc;
use crate::reply::Sink;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{PartRef, UploadRef};
use s3lite_services::cmd::{
    app, decryptObjectMeta, encryptBufferSize, encryptBufferThreshold, getOpts, metadataEncrypter, multipartChecksumType,
    putOptsFromReq, ObjRef, ParseSSECustomerRequest, ObjectInfoEncRange,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::hash::sha256;
use s3lite_services::internal::{crypto, etag as etagpkg, hash, http as xhttp};
use s3lite_services::sio;
use s3lite_services::vendor::net_http::ResponseWriter;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ErrInvalidCopySource, ErrInvalidDigest, ErrInvalidMaxParts, ErrInvalidPart, ErrSSEMultipartEncrypted};
use s3lite_types::reloc::readers::NewPutObjReader;
use s3lite_types::reloc::reserved::ReservedMetadataPrefix;
use s3s::dto::{UploadPartInput, UploadPartOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) async fn upload_part(mut req: S3Request<UploadPartInput>) -> S3Result<S3Response<UploadPartOutput>> {
    let mut job = PartJob::prepare(&req).await?;
    let body = body_reader(req.input.body.take(), req.trailing_headers.clone(), job.trailers.clone());
    let mut pipe = job.pipeline(body)?;
    let key = job.encrypt(&mut pipe).await?;
    let part = job.store(pipe).await?;
    job.reply(part, &key).await
}

struct PartJob {
    w: Write,
    size: i64,
    md5: String,
    upload_id: String,
    part_id: i32,
    info: MultipartInfo,
    opts: ObjectOptions,
    index: Option<crate::chain::IndexFn>,
    checksum: Option<Arc<hash::Reader>>,
    trailers: Trailers,
}

impl PartJob {
    async fn prepare(req: &S3Request<UploadPartInput>) -> S3Result<PartJob> {
        let i = &req.input;
        let mut w = Write::open("PutObjectPart", req, &i.bucket, &i.key)?;
        let md5 = precheck(&w.shim)?;
        let size = checked_size(i.content_length)?;
        check_part_number(i.part_number)?;
        w.enforce_quota(size).await?;
        let (opts, info) = multipart_info(&w, &i.upload_id).await?;
        w.evaluate_trust().await?;
        w.trust.replica = w.trust.trusted && stored_replica(&info);
        w.apply_trust();
        let trailers = trailer_slot(&mut w.shim);
        Ok(PartJob { w, size, md5, upload_id: i.upload_id.clone(), part_id: i.part_number, info, opts, index: None, checksum: None, trailers })
    }

    /// The body through the compressor (when the upload is compressed) and the hash reader.
    fn pipeline(&mut self, body: Box<dyn hash::AnyReader>) -> S3Result<Pipeline> {
        let sha256 = payload_sha256(&self.w.shim);
        let input = Input { reader: body, size: self.size, actual: self.size, md5: self.md5.clone(), sha256 };
        let (input, comp) = if self.is_compressed() { self.compress(input)? } else { (input, Compression::none()) };
        self.index = comp.index;
        let mode = HashMode { ignore_checksum_value: input.size < 0, kms: crypto::S3KMS.IsEncrypted(&self.info.UserDefined) };
        let hash = hashed(&self.w, input, mode)?;
        if self.checksum.is_none() {
            self.prepare_checksum(&hash)?;
            self.checksum = Some(hash.clone());
        }
        let mut preader = NewPutObjReader(hash.clone());
        preader.setChecksumReader(self.checksum.clone());
        Ok(Pipeline { size: hash.Size(), hash, preader, actual: self.size, _guard: comp.guard })
    }

    fn is_compressed(&self) -> bool {
        self.info.UserDefined.contains_key(&format!("{ReservedMetadataPrefix}compression"))
    }

    fn compress(&mut self, input: Input) -> S3Result<(Input, Compression)> {
        let w = &self.w;
        let plain = hash::NewReader(&w.cx.ctx, input.reader, input.size, &input.md5, &input.sha256, input.actual).map_err(|e| w.fail(&e))?;
        plain.AddChecksum(&w.shim, false).map_err(|_| from_code(s3lite_types::reloc::api_errors::ErrInvalidChecksum))?;
        self.prepare_checksum(&plain)?;
        let plain = Arc::new(plain);
        self.checksum = Some(plain.clone());
        Ok(compressed(&self.w, plain, self.size))
    }

    /// The part must carry the checksum algorithm the upload was created with (or the server computes it).
    fn prepare_checksum(&self, reader: &hash::Reader) -> S3Result<()> {
        prepare_multipart_checksum(reader, &self.info.UserDefined).map_err(|e| self.w.fail(&e))
    }

    /// Part encryption: the part key derives from the object key of the upload; an SSE-C upload takes the client key.
    async fn encrypt(&mut self, pipe: &mut Pipeline) -> S3Result<crypto::ObjectKey> {
        let mut key = crypto::ObjectKey::default();
        let meta = self.info.UserDefined.clone();
        if !crypto::IsEncrypted(&meta).1 {
            return Ok(key);
        }
        if !crypto::SSEC.IsRequested(&self.w.shim.Header) && crypto::SSEC.IsEncrypted(&meta) && !self.w.trust.replica {
            return Err(from_code(ErrSSEMultipartEncrypted));
        }
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        self.opts = putOptsFromReq(&app().buckets, &self.w.cx.ctx, &self.w.shim, target, Some(meta.clone())).await.map_err(|e| self.w.fail(&e))?;
        if !self.w.trust.replica || !crypto::SSEC.IsEncrypted(&meta) {
            key = self.object_key(&meta).await?;
            self.wrap_encryptor(pipe, &key)?;
            seal_index(self, &key);
        }
        Ok(key)
    }

    async fn object_key(&self, meta: &std::collections::HashMap<String, String>) -> S3Result<crypto::ObjectKey> {
        let client = if crypto::SSEC.IsRequested(&self.w.shim.Header) {
            ParseSSECustomerRequest(&self.w.shim).map_err(|e| self.w.fail(&e))?
        } else {
            Vec::new()
        };
        let raw = decryptObjectMeta(&client, &self.w.bucket, &self.w.key, meta).await.map_err(|e| self.w.fail(&e))?;
        let mut key = crypto::ObjectKey::default();
        let n = raw.len().min(key.0.len());
        key.0[..n].copy_from_slice(&raw[..n]);
        Ok(key)
    }

    fn wrap_encryptor(&mut self, pipe: &mut Pipeline, key: &crypto::ObjectKey) -> S3Result<()> {
        let part_key = key.DerivePartKey(self.part_id as u32);
        let plain: Box<dyn std::io::Read + Send> = if pipe.size > encryptBufferThreshold {
            Box::new(std::io::BufReader::with_capacity(encryptBufferSize as usize, ArcHashRead(pipe.hash.clone())))
        } else {
            Box::new(ArcHashRead(pipe.hash.clone()))
        };
        let nonce = part_nonce(&self.upload_id, self.part_id);
        let config = sio::Config { Key: part_key.to_vec(), Nonce: Some(nonce), ..Default::default() };
        let reader: Box<dyn std::io::Read + Send> = sio::EncryptReader(plain, config).map_err(|e| self.w.fail(&e))?;
        let sealed = if pipe.size >= 0 { ObjectInfo { Size: pipe.size, ..Default::default() }.EncryptedSize() } else { -1 };
        let stream = Chain::wrap(reader, pipe.hash.clone()).boxed();
        let encrypted = hash::NewReader(&self.w.cx.ctx, stream, sealed, "", "", pipe.actual).map_err(|e| self.w.fail(&e))?;
        encrypted.AddChecksum(&self.w.shim, true).map_err(|_| from_code(s3lite_types::reloc::api_errors::ErrInvalidChecksum))?;
        pipe.hash = Arc::new(encrypted);
        pipe.preader.WithEncryption(pipe.hash.clone(), key).map_err(|e| self.w.fail(&e))?;
        self.opts.EncryptFn = Some(metadataEncrypter(key.clone()));
        Ok(())
    }

    async fn store(&mut self, pipe: Pipeline) -> S3Result<PartInfo> {
        self.opts.IndexCB = self.index.take();
        self.opts.ReplicationRequest = self.w.trust.trusted;
        let upload = UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id);
        let part = PartRef { upload, partID: self.part_id };
        self.w.cx.objects.PutObjectPart(&self.w.cx.ctx, part, pipe.preader, self.opts.clone()).await.map_err(|e| self.w.fail(&e))
    }

    async fn reply(self, part: PartInfo, key: &crypto::ObjectKey) -> S3Result<S3Response<UploadPartOutput>> {
        let mut sink = Sink::default();
        let shown = self.shown_etag(&part.ETag, key, sink.writer());
        sink.writer().Header().Set(xhttp::ETag, &format!("\"{shown}\""));
        hash::TransferChecksumHeader(sink.writer(), &self.w.shim);
        let mut resp = S3Response::new(UploadPartOutput { e_tag: etag(&shown), ..Default::default() });
        sink.apply(&mut resp);
        Ok(resp)
    }

    /// The ETag the client sees; the SSE headers of the upload go to `out`.
    fn shown_etag(&self, stored: &str, key: &crypto::ObjectKey, out: &mut dyn ResponseWriter) -> String {
        let mut oi = ObjectInfo { ETag: stored.to_string(), UserDefined: self.info.UserDefined.clone(), ..Default::default() };
        put_enc::echo(&self.w, &mut oi, key, out);
        oi.ETag
    }
}

/// Copy source and Content-MD5 are validated before the body is read; returns the declared MD5 (hex).
fn precheck(shim: &s3lite_services::vendor::net_http::Request) -> S3Result<String> {
    if shim.Header.contains_key(xhttp::AmzCopySource) {
        return Err(from_code(ErrInvalidCopySource));
    }
    etagpkg::FromContentMD5(&shim.Header).map(|e| e.String()).map_err(|_| from_code(ErrInvalidDigest))
}

fn check_part_number(part: i32) -> S3Result<()> {
    if part <= 0 {
        return Err(from_code(ErrInvalidPart));
    }
    if s3lite_kernel::domain::kernel::objnames::isMaxPartID(part) {
        return Err(from_code(ErrInvalidMaxParts));
    }
    Ok(())
}

/// The upload record; an SSE-C upload is addressed with the client key.
async fn multipart_info(w: &Write, upload_id: &str) -> S3Result<(ObjectOptions, MultipartInfo)> {
    let opts = if crypto::SSEC.IsRequested(&w.shim.Header) {
        getOpts(&app().buckets, &w.cx.ctx, &w.shim, &w.bucket, &w.key).await.map_err(|e| w.fail(&e))?
    } else {
        ObjectOptions::default()
    };
    let upload = UploadRef::new(&w.bucket, &w.key, upload_id);
    let info = w.cx.objects.GetMultipartInfo(&w.cx.ctx, upload, opts.clone()).await.map_err(|e| w.fail(&e))?;
    Ok((opts, info))
}

/// Whether the upload was created as a replica (replica trust needs both the marker and the stored status).
fn stored_replica(info: &MultipartInfo) -> bool {
    info.UserDefined.get(xhttp::AmzBucketReplicationStatus).is_some_and(|s| *s == replication::Replica.to_string())
}

fn part_nonce(upload_id: &str, part_id: i32) -> [u8; 12] {
    let sum = sha256::Sum256(format!("{upload_id}{part_id}").as_bytes());
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&sum[..12]);
    nonce
}

/// Validates the part checksum algorithm against the one of the upload, or installs the server-side hasher when the client
/// sent none; it must run before compression or encryption consume the reader.
fn prepare_multipart_checksum(reader: &hash::Reader, upload: &std::collections::HashMap<String, String>) -> anyhow::Result<()> {
    let (want, announced) = multipartChecksumType(upload);
    if !announced {
        return Ok(());
    }
    let mut got = reader.ContentCRCType();
    if !got.IsSet() && reader.ServerSideChecksumType().IsSet() {
        got = reader.ServerSideChecksumType();
    }
    if !want.IsSet() || (got.IsSet() && got.Base() != want) {
        anyhow::bail!("checksum missing, want {:?}, got {:?}", upload.get(hash::SrvMultipartChecksum), got.String());
    }
    if !got.IsSet() {
        reader.AddServerSideChecksumHasher(want);
    }
    Ok(())
}

fn seal_index(job: &mut PartJob, key: &crypto::ObjectKey) {
    if let Some(cb) = job.index.take() {
        job.index = Some(crate::chain::seal_index(key.clone(), cb));
    }
}
