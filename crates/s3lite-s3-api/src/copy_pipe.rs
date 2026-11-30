//! The data path of CopyObject: the source reader through the hash reader, the optional S2 compressor and the optional
//! encryptor (SSE of the destination), the choice of the stored checksum, the copy plan of the object layer and the
//! in-place rotation of an SSE-C key (which never touches the stored bytes).
use crate::sure::sure;
use crate::chain::{seal_options_index, ArcHashRead, Chain, CloseGuard};
use crate::copy::{Job, Lock};
use crate::copy_src::{Opened, SourceReader};
use crate::errors::from_code;
use crate::put::MIN_COMPRESSIBLE_SIZE;
use s3lite_services::cmd::{
    is_compressible, copy_rewrites_object_data, enc_log_once_if, metadata_encrypter, new_encrypt_reader, rotate_key, EncryptionError, ObjectInfoEncRange, RotateKeyRequest, SealRequest,
    ObjectInfoMetaCrypt, parse_sse_copy_customer_request, parse_sse_customer_request,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag, hash, kms};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::ERR_INVALID_SSE_CUSTOMER_ALGORITHM;
use s3lite_types::reloc::readers::{new_put_obj_reader, PutObjReader};
use s3lite_types::reloc::reserved::{has_internal_prefix, RESERVED_METADATA_PREFIX};
use s3s::S3Result;
use std::collections::HashMap;
use std::sync::Arc;

/// What the copy hands to the object layer as the data of the destination.
pub(crate) struct Built {
    pub preader: PutObjReader,
    pub _guard: CloseGuard,
}

/// The SSE of the source and of the destination.
pub(crate) struct EncPlan {
    pub source: bool,
    pub target: bool,
    pub source_ssec: bool,
    pub target_ssec: bool,
    pub new_key: Vec<u8>,
    pub new_key_id: String,
    pub kms_ctx: kms::Context,
}

/// The compression entries of the source (kept when the copy stays metadata-only).
pub(crate) fn compression_entries(info: &ObjectInfo) -> HashMap<String, String> {
    ["compression", "actual-size"]
        .iter()
        .filter_map(|n| {
            let key = format!("{RESERVED_METADATA_PREFIX}{n}");
            info.user_defined.get(&key).map(|value| (key, value.clone()))
        })
        .collect()
}

impl Job {
    /// The data stages: hash reader over the source, then either the in-place key rotation or the (re)compression and
    /// (re)encryption into the destination.
    pub(crate) async fn build(&mut self, lock: &Lock, opened: &Opened) -> S3Result<Built> {
        self.compress = is_compressible(self.w.state.host_ports(), &self.w.head.headers, &self.w.key) && self.actual > MIN_COMPRESSIBLE_SIZE;
        let first = self.first_reader(lock, &opened.reader)?;
        let mut preader = new_put_obj_reader(first.clone());
        if self.is_raw_ssec_metadata_update() {
            // Plan an in-place update of the addressed version. Its reader contains ciphertext.
            self.plan_copy(lock).await?;
            self.dst_opts.server_side_encryption = None;
            self.enc_meta = [crypto::META_ALGORITHM, crypto::META_IV, crypto::META_SEALED_KEY_SSEC, crypto::META_MULTIPART]
                .into_iter()
                .filter_map(|name| self.info.user_defined.get(name).map(|value| (name.to_owned(), value.clone())))
                .collect();
            return Ok(Built { preader, _guard: CloseGuard(None) });
        }
        let enc = self.encryption_plan()?;
        let mut guard = CloseGuard(None);
        if let Some(metadata) = self.rotate_in_place(lock, &enc).await? {
            self.enc_meta = metadata;
            self.info.metadata_only = true;
            self.info.key_rotation = true;
        } else {
            (preader, guard) = self.reencrypt(lock, &enc, first).await?;
        }
        Ok(Built { preader, _guard: guard })
    }

    /// A peer forwards metadata separately from data. For an existing SSE-C version, preserve the local ciphertext and
    /// checksum when the request changes only metadata. Bucket default encryption applies to new data.
    fn is_raw_ssec_metadata_update(&self) -> bool {
        let headers = &self.w.cx.head.headers;
        self.w.trust.replica
            && self.info.metadata_only
            && !self.info.legacy
            && !self.dst_opts.version_id.is_empty()
            && self.src_opts.version_id == self.dst_opts.version_id
            && crate::copy_meta::meta_replace(headers)
            && crypto::SSEC.is_encrypted(&self.info.user_defined)
            && !crypto::SSE_COPY.is_requested(headers)
            && !crypto::requested(headers)
            && !hash::new_checksum_header(headers).is_set()
    }

    /// The source through the hash reader (a compressed destination also needs the MD5 of the plain content).
    fn first_reader(&self, lock: &Lock, source: &SourceReader) -> S3Result<Arc<hash::Reader>> {
        let stream: Box<dyn hash::AnyReader> = if self.compress {
            let md5 = etag::new_reader(lock.ctx.to_token(), Box::new(source.clone()), etag::ETag::default(), &[]);
            Box::new(hash::EtagReader(md5))
        } else {
            Box::new(hash::PlainReader(Box::new(hash::SyncAdapter(source.clone()))))
        };
        let reader = crate::chain::hash_reader(&lock.ctx, stream, hash::Options { size: self.actual, actual_size: self.actual, ..Default::default() });
        Ok(Arc::new(reader))
    }

    /// What the request and the source say about encryption; contradictions are refused.
    fn encryption_plan(&self) -> S3Result<EncPlan> {
        let (headers, ud) = (&self.w.head.headers, &self.info.user_defined);
        if !crypto::is_encrypted(ud).1 && crypto::SSE_COPY.is_requested(headers) {
            return Err(self.w.fail(&anyhow::Error::new(EncryptionError::InvalidEncryptionParameters)));
        }
        if crypto::SSEC.is_encrypted(ud) && !crypto::SSE_COPY.is_requested(headers) && !self.w.trust.replica {
            return Err(from_code(ERR_INVALID_SSE_CUSTOMER_ALGORITHM));
        }
        let source_ssec = crypto::SSEC.is_encrypted(ud) && crypto::SSE_COPY.is_requested(headers);
        let source = source_ssec || crypto::S3KMS.is_encrypted(ud) || crypto::S3.is_encrypted(ud);
        let target_ssec = crypto::SSEC.is_requested(headers);
        let target = target_ssec || crypto::S3.is_requested(headers) || crypto::S3KMS.is_requested(headers);
        let new_key = if target_ssec { parse_sse_customer_request(&self.w.head).map_err(|error| self.w.fail(&error))? } else { Vec::new() };
        let (new_key_id, kms_ctx) = self.kms_parameters()?;
        Ok(EncPlan { source, target, source_ssec, target_ssec, new_key, new_key_id, kms_ctx })
    }

    fn kms_parameters(&self) -> S3Result<(String, kms::Context)> {
        if !crypto::S3KMS.is_requested(&self.w.head.headers) {
            return Ok((String::new(), kms::Context::default()));
        }
        let (id, context) = crypto::S3KMS.parse_http(Some(&self.w.head.headers)).map_err(|error| self.w.fail(&error))?;
        Ok((id, context.unwrap_or_default()))
    }

    /// An SSE-C key change of an object that stays where it is rewraps the object key held in the metadata; any copy that
    /// stores new data (another pool, a checksum the client asks for, a new storage class) re-encrypts instead.
    async fn rotate_in_place(&mut self, lock: &Lock, enc: &EncPlan) -> S3Result<Option<HashMap<String, String>>> {
        let options = self.copy_src_opts();
        let wants_checksum = hash::new_checksum_header(&self.w.head.headers).is_set();
        let rewrites = copy_rewrites_object_data(self.info.metadata_only, &options, &self.dst_opts);
        let possible = self.same && enc.source_ssec && enc.target_ssec && !self.class_changed && !self.info.legacy && !rewrites;
        if !(possible && (self.w.trust.replica || !wants_checksum)) {
            return Ok(None);
        }
        let plan = self.w.cx.objects.prepare_copy_object(&lock.ctx, self.spec(self.info.clone())).await.map_err(|error| self.w.fail(&error))?;
        let rewrite = plan.rewrite;
        self.dst_opts.copy_plan = Some(Arc::new(plan));
        if rewrite {
            return Ok(None);
        }
        self.rewrap_key(lock, enc).await.map(Some)
    }

    async fn rewrap_key(&self, lock: &Lock, enc: &EncPlan) -> S3Result<HashMap<String, String>> {
        let old_key = parse_sse_copy_customer_request(&self.w.head.headers, &self.info.user_defined).map_err(|error| self.w.fail(&error))?;
        let mut metadata: HashMap<String, String> =
            self.info.user_defined.iter().filter(|(k, _)| has_internal_prefix(k)).map(|(k, value)| (k.clone(), value.clone())).collect();
        let (bucket, object) = (&self.src.bucket, &self.src.object);
        rotate_key(self.w.state.host_ports(), &lock.ctx, RotateKeyRequest { old_key: &old_key, new_key_id: &enc.new_key_id, new_key: &enc.new_key, bucket, object, crypto_ctx: enc.kms_ctx.clone() }, &mut metadata)
            .await
            .map_err(|error| self.w.fail(&error))?;
        Ok(metadata)
    }

    /// The copy writes new data: the stored size, the checksum, the plan, compression, encryption.
    async fn reencrypt(&mut self, lock: &Lock, enc: &EncPlan, first: Arc<hash::Reader>) -> S3Result<(PutObjReader, CloseGuard)> {
        if (enc.source || enc.target) && !self.info.key_rotation {
            self.info.metadata_only = false;
        }
        let size = self.target_size(enc);
        self.choose_checksum(&first).await;
        self.plan_copy(lock).await?;
        let (mut current, mut preader, guard) = self.compress_stage(lock, first)?;
        if enc.target {
            current = self.encrypt_stage(lock, enc, (&current, &mut preader), size).await?;
        }
        if enc.source {
            crypto::remove_internal_entries(&mut self.info.user_defined);
        }
        self.info.reader = Some(current);
        Ok((preader, guard))
    }

    /// The size of the stored bytes (-1: not known, a compressed stream).
    fn target_size(&self, enc: &EncPlan) -> i64 {
        match (self.compress, enc.source, enc.target) {
            (true, _, _) => -1,
            (false, false, false) => self.info.get_actual_size().unwrap_or_default(),
            (false, true, true) => ObjectInfo { size: self.actual, ..Default::default() }.encrypted_size(),
            (false, false, true) => self.info.encrypted_size(),
            (false, true, false) => self.info.decrypted_size().0,
        }
    }

    /// The checksum the destination carries: the one the client asks for, the source's (a multipart one is recomputed over
    /// the whole object), or CRC-64NVME like S3 gives every copied object.
    async fn choose_checksum(&mut self, first: &hash::Reader) {
        let asked = hash::new_checksum_header(&self.w.head.headers);
        if asked.is_set() {
            return self.recompute(first, asked.base());
        }
        let stored = self.info.decrypt_checksum(self.w.state.host_ports(), &self.w.head.headers).await.unwrap_or_else(|error| {
            let id = format!("copy-object-decrypt-checksums-{}{}", self.src.bucket, self.src.object);
            enc_log_once_if(&self.w.cx.ctx, anyhow::anyhow!("Unable to decryptChecksum for object: {}: {error}", self.src.object), &id, &[]);
            Vec::new()
        });
        let want = hash::checksum_from_bytes(&stored);
        match want {
            Some(w) if w.type_.is_multipart_composite() => self.recompute(first, w.type_.base()),
            Some(w) => self.dst_opts.want_checksum = Some(w),
            None => self.recompute(first, hash::CHECKSUM_CRC64_NVME),
        }
    }

    fn recompute(&mut self, first: &hash::Reader, kind: hash::ChecksumType) {
        self.dst_opts.want_server_side_checksum_type = kind.clone();
        first.add_server_side_checksum_hasher(kind);
        self.dst_opts.want_checksum = None;
    }

    /// The object layer plans where the destination goes; an in-place key rotation did that already.
    async fn plan_copy(&mut self, lock: &Lock) -> S3Result<()> {
        if self.dst_opts.copy_plan.is_some() {
            return Ok(());
        }
        let mut info = self.info.clone();
        info.metadata_only = self.info.metadata_only && !self.dst_opts.want_server_side_checksum_type.is_set();
        let plan = self.w.cx.objects.prepare_copy_object(&lock.ctx, self.spec(info)).await.map_err(|error| self.w.fail(&error))?;
        self.dst_opts.copy_plan = Some(Arc::new(plan));
        Ok(())
    }

    /// The destination is compressed: the compressor reads the plain content, the checksum stays bound to it.
    fn compress_stage(&mut self, lock: &Lock, first: Arc<hash::Reader>) -> S3Result<(Arc<hash::Reader>, PutObjReader, CloseGuard)> {
        if !self.compress {
            return Ok((first.clone(), new_put_obj_reader(first), CloseGuard(None)));
        }
        let (input, comp) = crate::put::compressed(&self.w, first.clone(), self.actual);
        self.dst_opts.index_cb = comp.index;
        let stored = crate::chain::hash_reader(&lock.ctx, input.reader, hash::Options { size: -1, actual_size: self.actual, ..Default::default() });
        let stored = Arc::new(stored);
        let mut preader = new_put_obj_reader(stored.clone());
        preader.set_checksum_reader(Some(first));
        Ok((stored, preader, comp.guard))
    }

    /// The destination is encrypted: the encryptor reads the stream so far, the object key is sealed into the metadata.
    async fn encrypt_stage(
        &mut self,
        lock: &Lock,
        enc: &EncPlan,
        (current, preader): (&Arc<hash::Reader>, &mut PutObjReader),
        size: i64,
    ) -> S3Result<Arc<hash::Reader>> {
        let (kind, _) = crypto::is_requested(&self.w.head.headers);
        let token = lock.ctx.to_token();
        let content = Box::new(ArcHashRead(current.clone()));
        let (w, key) = (&self.w, &enc.new_key);
        let (reader, object_key) =
            new_encrypt_reader(w.state.host_ports(), &token, content, SealRequest { kind, key_id: &enc.new_key_id, key, bucket: &w.bucket, object: &w.key, crypto_ctx: enc.kms_ctx.clone() }, &mut self.enc_meta)
                .await
                .map_err(|error| w.fail(&error))?;
        let stream = Chain::wrap(reader, current.clone()).boxed();
        let sealed = crate::chain::hash_reader(&lock.ctx, stream, hash::Options { size, actual_size: self.actual, ..Default::default() });
        let sealed = Arc::new(sealed);
        sure(preader.with_encryption(sealed.clone(), &object_key));
        seal_options_index(&mut self.dst_opts, &object_key);
        self.dst_opts.encrypt_fn = Some(metadata_encrypter(object_key));
        Ok(sealed)
    }
}
