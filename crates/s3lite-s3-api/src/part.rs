//! UploadPart: one part of a multipart upload through the same compress / hash / encrypt chain as PutObject. The upload
//! decides the treatment (its metadata says whether the object is compressed or encrypted); the client may only add the
//! SSE-C key.
use crate::sure::sure;
use s3lite_services::cmd::ReqHead;
use http::HeaderMap;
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
    decrypt_object_meta_with, ENCRYPT_BUFFER_SIZE, ENCRYPT_BUFFER_THRESHOLD, get_opts, metadata_encrypter,
    prepare_multipart_checksum_reader, put_opts_from_req, ObjRef, parse_sse_customer_request, ObjectInfoEncRange,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::{crypto, etag as etagpkg, hash, http as xhttp};
use s3lite_services::sio;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::api_errors::{ERR_ENTITY_TOO_LARGE, ERR_INVALID_DIGEST, ERR_INVALID_MAX_PARTS, ERR_INVALID_PART, ERR_SSE_MULTIPART_ENCRYPTED};
use s3lite_types::reloc::readers::new_put_obj_reader;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::dto::{UploadPartInput, UploadPartOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::sync::Arc;

pub(crate) const MAX_PART_SIZE: i64 = 5 * (1 << 30);

pub(crate) async fn upload_part(mut request: S3Request<UploadPartInput>) -> S3Result<S3Response<UploadPartOutput>> {
    let mut job = PartJob::prepare(&request).await?;
    let body = body_reader(request.input.body.take(), request.trailing_headers.clone(), job.trailers.clone());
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
    async fn prepare(request: &S3Request<UploadPartInput>) -> S3Result<PartJob> {
        let i = &request.input;
        let mut w = Write::open(request, &i.bucket, &i.key);
        let md5 = precheck(&w.head)?;
        let size = checked_size(i.content_length)?;
        check_part_number(i.part_number)?;
        w.enforce_quota(size).await?;
        let (options, info) = multipart_info(&w, &i.upload_id).await?;
        w.evaluate_trust().await?;
        // Peers can send framed ciphertext, so the public plaintext limit does not bound their request body.
        if size > MAX_PART_SIZE && !w.trust.trusted {
            return Err(from_code(ERR_ENTITY_TOO_LARGE));
        }
        w.trust.replica = w.trust.trusted && stored_replica(&info);
        w.apply_trust();
        let trailers = trailer_slot();
        Ok(PartJob { w, size, md5, upload_id: i.upload_id.clone(), part_id: i.part_number, info, opts: options, index: None, checksum: None, trailers })
    }

    /// The body through the compressor (when the upload is compressed) and the hash reader.
    fn pipeline(&mut self, body: Box<dyn hash::AnyReader>) -> S3Result<Pipeline> {
        let sha256 = payload_sha256(self.w.state.host_ports(), &self.w.head);
        let input = Input { reader: body, size: self.size, actual: self.size, md5: self.md5.clone(), sha256 };
        let (input, comp) = if self.is_compressed() { self.compress(input)? } else { (input, Compression::none()) };
        self.index = comp.index;
        let mode = HashMode { ignore_checksum_value: input.size < 0, kms: crypto::S3KMS.is_encrypted(&self.info.user_defined) };
        let hash = hashed(&self.w, input, mode, &self.trailers)?;
        if self.checksum.is_none() {
            self.prepare_checksum(&hash)?;
            self.checksum = Some(hash.clone());
        }
        let mut preader = new_put_obj_reader(hash.clone());
        preader.set_checksum_reader(self.checksum.clone());
        Ok(Pipeline { size: hash.size(), hash, preader, actual: self.size, _guard: comp.guard })
    }

    fn is_compressed(&self) -> bool {
        self.info.user_defined.contains_key(&format!("{RESERVED_METADATA_PREFIX}compression"))
    }

    fn compress(&mut self, input: Input) -> S3Result<(Input, Compression)> {
        let w = &self.w;
        let options = hash::Options {
            size: input.size,
            md5_hex: input.md5,
            sha256_hex: input.sha256,
            actual_size: input.actual,
            ..Default::default()
        };
        let plain = hash::new_reader(&w.cx.ctx, input.reader, options).map_err(|error| w.fail(&error))?;
        plain.add_checksum(&w.head.headers, Some(self.trailers.clone()), false).map_err(|_| from_code(s3lite_types::reloc::api_errors::ERR_INVALID_CHECKSUM))?;
        self.prepare_checksum(&plain)?;
        let plain = Arc::new(plain);
        self.checksum = Some(plain.clone());
        Ok(compressed(&self.w, plain, self.size))
    }

    /// The part must carry the checksum algorithm the upload was created with (or the server computes it).
    fn prepare_checksum(&self, reader: &hash::Reader) -> S3Result<()> {
        prepare_multipart_checksum_reader(reader, &self.info.user_defined, &self.w.bucket, &self.w.key).map_err(|error| self.w.fail(&error))
    }

    /// Part encryption: the part key derives from the object key of the upload; an SSE-C upload takes the client key.
    async fn encrypt(&mut self, pipe: &mut Pipeline) -> S3Result<crypto::ObjectKey> {
        let mut key = crypto::ObjectKey::default();
        let metadata = self.info.user_defined.clone();
        let customer_encrypted = crypto::SSEC.is_encrypted(&metadata);
        let raw_replica = self.w.trust.replica && customer_encrypted;
        check_customer_key(&self.w, customer_encrypted, raw_replica)?;
        if !crypto::is_encrypted(&metadata).1 {
            return Ok(key);
        }
        let target = ObjRef { bucket: &self.w.bucket, object: &self.w.key };
        self.opts = put_opts_from_req(&self.w.state.buckets, &self.w.cx.ctx, &self.w.head, target, Some(metadata.clone())).await.map_err(|error| self.w.fail(&error))?;
        if !raw_replica {
            key = self.object_key(&metadata).await?;
            self.wrap_encryptor(pipe, &key);
            seal_index(self, &key);
        }
        Ok(key)
    }

    async fn object_key(&self, metadata: &std::collections::HashMap<String, String>) -> S3Result<crypto::ObjectKey> {
        object_key(&self.w, metadata).await
    }

    fn wrap_encryptor(&mut self, pipe: &mut Pipeline, key: &crypto::ObjectKey) {
        let part_key = key.derive_part_key(self.part_id as u32);
        let plain: Box<dyn std::io::Read + Send> = if pipe.size > ENCRYPT_BUFFER_THRESHOLD {
            Box::new(std::io::BufReader::with_capacity(ENCRYPT_BUFFER_SIZE as usize, ArcHashRead(pipe.hash.clone())))
        } else {
            Box::new(ArcHashRead(pipe.hash.clone()))
        };
        // No nonce here: the part key is the same for every upload of this part, so the encryptor must draw a fresh
        // random one. Readers take it from the package headers.
        let config = sio::Config { key: part_key.to_vec(), ..Default::default() };
        let reader: Box<dyn std::io::Read + Send> = sure(sio::encrypt_reader(plain, config));
        let sealed = if pipe.size >= 0 { ObjectInfo { size: pipe.size, ..Default::default() }.encrypted_size() } else { -1 };
        let stream = Chain::wrap(reader, pipe.hash.clone()).boxed();
        let encrypted = crate::chain::hash_reader(&self.w.cx.ctx, stream, hash::Options { size: sealed, actual_size: pipe.actual, ..Default::default() });
        // The plaintext reader has already validated the same checksum headers.
        sure(encrypted.add_checksum(&self.w.head.headers, Some(self.trailers.clone()), true));
        pipe.hash = Arc::new(encrypted);
        sure(pipe.preader.with_encryption(pipe.hash.clone(), key));
        self.opts.encrypt_fn = Some(metadata_encrypter(key.clone()));
    }

    async fn store(&mut self, pipe: Pipeline) -> S3Result<PartInfo> {
        self.opts.index_cb = self.index.take();
        self.opts.replication_request = self.w.trust.trusted;
        let upload = UploadRef::new(&self.w.bucket, &self.w.key, &self.upload_id);
        let part = PartRef { upload, part_id: self.part_id };
        self.w.cx.objects.put_object_part(&self.w.cx.ctx, part, pipe.preader, self.opts.clone()).await.map_err(|error| self.w.fail(&error))
    }

    async fn reply(self, part: PartInfo, key: &crypto::ObjectKey) -> S3Result<S3Response<UploadPartOutput>> {
        let mut sink = Sink::default();
        let shown = self.shown_etag(&part.e_tag, key, &mut sink.headers);
        xhttp::hdr::set(&mut sink.headers, xhttp::E_TAG, &format!("\"{shown}\""));
        let trailer = self.trailers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        { let headers = &mut sink.headers; hash::transfer_checksum_header(headers, &self.w.head.headers, Some(&trailer)); }
        let mut response = S3Response::new(UploadPartOutput { e_tag: etag(&shown), ..Default::default() });
        sink.apply(&mut response);
        Ok(response)
    }

    /// The ETag the client sees; the SSE headers of the upload go to `out`.
    fn shown_etag(&self, stored: &str, key: &crypto::ObjectKey, out: &mut HeaderMap) -> String {
        let mut oi = ObjectInfo { e_tag: stored.to_string(), user_defined: self.info.user_defined.clone(), ..Default::default() };
        put_enc::echo(&self.w, &mut oi, key, out);
        oi.e_tag
    }
}

/// Parts use the encryption mode selected when the multipart upload began.
pub(crate) fn check_customer_key(writer: &Write, customer_encrypted: bool, raw_replica: bool) -> S3Result<()> {
    let supplied = crypto::SSEC.is_requested(&writer.head.headers);
    if supplied != customer_encrypted && !raw_replica {
        return Err(from_code(ERR_SSE_MULTIPART_ENCRYPTED));
    }
    Ok(())
}

/// Content-MD5 is validated before the body is read; returns the declared MD5 (hex).
fn precheck(head: &ReqHead) -> S3Result<String> {
    etagpkg::from_content_md5(&head.headers.clone()).map(|error| error.string()).map_err(|_| from_code(ERR_INVALID_DIGEST))
}

pub(crate) fn check_part_number(part: i32) -> S3Result<()> {
    if part <= 0 {
        return Err(from_code(ERR_INVALID_PART));
    }
    if s3lite_kernel::domain::kernel::objnames::is_max_part_id(part) {
        return Err(from_code(ERR_INVALID_MAX_PARTS));
    }
    Ok(())
}

/// The upload record; an SSE-C upload is addressed with the client key.
async fn multipart_info(writer: &Write, upload_id: &str) -> S3Result<(ObjectOptions, MultipartInfo)> {
    let options = if crypto::SSEC.is_requested(&writer.head.headers) {
        get_opts(&writer.state.buckets, &writer.cx.ctx, &writer.head, &writer.bucket, &writer.key).await.map_err(|error| writer.fail(&error))?
    } else {
        ObjectOptions::default()
    };
    let upload = UploadRef::new(&writer.bucket, &writer.key, upload_id);
    let info = writer.cx.objects.get_multipart_info(&writer.cx.ctx, upload, options.clone()).await.map_err(|error| writer.fail(&error))?;
    Ok((options, info))
}

/// Whether the upload was created as a replica (replica trust needs both the marker and the stored status).
fn stored_replica(info: &MultipartInfo) -> bool {
    info.user_defined.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS).is_some_and(|status| *status == replication::REPLICA.to_string())
}

/// The nonce parts were written with before each upload drew its own; only tests build such a stream.
#[cfg(test)]
pub(crate) fn part_nonce(upload_id: &str, part_id: i32) -> [u8; 12] {
    let sum = s3lite_services::internal::hash::sha256::sum256(format!("{upload_id}{part_id}").as_bytes());
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&sum[..12]);
    nonce
}

fn seal_index(job: &mut PartJob, key: &crypto::ObjectKey) {
    if let Some(cb) = job.index.take() {
        job.index = Some(crate::chain::seal_index(key.clone(), cb));
    }
}

/// The object key of an encrypted upload: unsealed with the client key (SSE-C) or the KMS (SSE-S3).
pub(crate) async fn object_key(writer: &Write, metadata: &std::collections::HashMap<String, String>) -> S3Result<crypto::ObjectKey> {
    let client = if crypto::SSEC.is_requested(&writer.head.headers) {
        parse_sse_customer_request(&writer.head).map_err(|error| writer.fail(&error))?
    } else {
        Vec::new()
    };
    let raw = decrypt_object_meta_with(writer.state.host_ports(), &client, &writer.bucket, &writer.key, metadata).await.map_err(|error| writer.fail(&error))?;
    let mut key = crypto::ObjectKey::default();
    let n = raw.len().min(key.0.len());
    key.0[..n].copy_from_slice(&raw[..n]);
    Ok(key)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod customer_key_tests;

#[cfg(test)]
mod size_tests;

#[cfg(test)]
mod nonce_tests;
