//! The data path of CopyObject: the source reader through the hash reader, the optional S2 compressor and the optional
//! encryptor (SSE of the destination), the choice of the stored checksum, the copy plan of the object layer and the
//! in-place rotation of an SSE-C key (which never touches the stored bytes).
use crate::chain::{seal_options_index, ArcHashRead, Chain, CloseGuard};
use crate::copy::{Job, Lock};
use crate::copy_src::{Opened, SourceReader};
use crate::errors::from_code;
use crate::put::MIN_COMPRESSIBLE_SIZE;
use s3lite_services::cmd::{
    isCompressible, copyRewritesObjectData, encLogOnceIf, metadataEncrypter, newEncryptReader, rotateKey, EncryptionError, ObjectInfoEncRange,
    ObjectInfoMetaCrypt, ParseSSECopyCustomerRequest, ParseSSECustomerRequest,
};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag, hash, kms};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::ErrInvalidSSECustomerAlgorithm;
use s3lite_types::reloc::readers::{NewPutObjReader, PutObjReader};
use s3lite_types::reloc::reserved::{has_internal_prefix, ReservedMetadataPrefix};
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
            let key = format!("{ReservedMetadataPrefix}{n}");
            info.UserDefined.get(&key).map(|v| (key, v.clone()))
        })
        .collect()
}

impl Job {
    /// The data stages: hash reader over the source, then either the in-place key rotation or the (re)compression and
    /// (re)encryption into the destination.
    pub(crate) async fn build(&mut self, lock: &Lock, opened: &Opened) -> S3Result<Built> {
        self.compress = isCompressible(&self.w.state.cfg, &self.w.shim.Header, &self.w.key) && self.actual > MIN_COMPRESSIBLE_SIZE;
        let first = self.first_reader(lock, &opened.reader)?;
        let mut preader = NewPutObjReader(first.clone());
        let enc = self.encryption_plan()?;
        let mut guard = CloseGuard(None);
        if let Some(meta) = self.rotate_in_place(lock, &enc).await? {
            self.enc_meta = meta;
            self.info.metadataOnly = true;
            self.info.keyRotation = true;
        } else {
            (preader, guard) = self.reencrypt(lock, &enc, first).await?;
        }
        Ok(Built { preader, _guard: guard })
    }

    /// The source through the hash reader (a compressed destination also needs the MD5 of the plain content).
    fn first_reader(&self, lock: &Lock, source: &SourceReader) -> S3Result<Arc<hash::Reader>> {
        let stream: Box<dyn hash::AnyReader> = if self.compress {
            let md5 = etag::NewReader(lock.ctx.to_token(), Box::new(source.clone()), etag::ETag::default(), &[]);
            Box::new(hash::EtagReader(md5))
        } else {
            Box::new(hash::PlainReader(Box::new(hash::SyncAdapter(source.clone()))))
        };
        let reader = hash::NewReader(&lock.ctx, stream, self.actual, "", "", self.actual).map_err(|e| self.w.fail(&e))?;
        Ok(Arc::new(reader))
    }

    /// What the request and the source say about encryption; contradictions are refused.
    fn encryption_plan(&self) -> S3Result<EncPlan> {
        let (h, ud) = (&self.w.shim.Header, &self.info.UserDefined);
        if !crypto::IsEncrypted(ud).1 && crypto::SSECopy.IsRequested(&h.to_header_map()) {
            return Err(self.w.fail(&anyhow::Error::new(EncryptionError::InvalidEncryptionParameters)));
        }
        if crypto::SSEC.IsEncrypted(ud) && !crypto::SSECopy.IsRequested(&h.to_header_map()) && !self.w.trust.replica {
            return Err(from_code(ErrInvalidSSECustomerAlgorithm));
        }
        let source_ssec = crypto::SSEC.IsEncrypted(ud) && crypto::SSECopy.IsRequested(&h.to_header_map());
        let source = source_ssec || crypto::S3KMS.IsEncrypted(ud) || crypto::S3.IsEncrypted(ud);
        let target_ssec = crypto::SSEC.IsRequested(&h.to_header_map());
        let target = target_ssec || crypto::S3.IsRequested(&h.to_header_map()) || crypto::S3KMS.IsRequested(&h.to_header_map());
        let new_key = if target_ssec { ParseSSECustomerRequest(&self.w.shim).map_err(|e| self.w.fail(&e))? } else { Vec::new() };
        let (new_key_id, kms_ctx) = self.kms_parameters()?;
        Ok(EncPlan { source, target, source_ssec, target_ssec, new_key, new_key_id, kms_ctx })
    }

    fn kms_parameters(&self) -> S3Result<(String, kms::Context)> {
        if !crypto::S3KMS.IsRequested(&self.w.shim.Header.to_header_map()) {
            return Ok((String::new(), kms::Context::default()));
        }
        let (id, context) = crypto::S3KMS.ParseHTTP(Some(&self.w.shim.Header.to_header_map())).map_err(|e| self.w.fail(&e))?;
        Ok((id, context.unwrap_or_default()))
    }

    /// An SSE-C key change of an object that stays where it is rewraps the object key held in the metadata; any copy that
    /// stores new data (another pool, a checksum the client asks for, a new storage class) re-encrypts instead.
    async fn rotate_in_place(&mut self, lock: &Lock, enc: &EncPlan) -> S3Result<Option<HashMap<String, String>>> {
        let opts = self.copy_src_opts();
        let wants_checksum = hash::NewChecksumHeader(&self.w.shim.Header.to_header_map()).IsSet();
        let rewrites = copyRewritesObjectData(self.info.metadataOnly, &opts, &self.dst_opts);
        let possible = self.same && enc.source_ssec && enc.target_ssec && !self.class_changed && !self.info.Legacy && !rewrites;
        if !(possible && (self.w.trust.replica || !wants_checksum)) {
            return Ok(None);
        }
        let plan = self.w.cx.objects.prepareCopyObject(&lock.ctx, self.spec(self.info.clone())).await.map_err(|e| self.w.fail(&e))?;
        let rewrite = plan.rewrite;
        self.dst_opts.copyPlan = Some(Arc::new(plan));
        if rewrite {
            return Ok(None);
        }
        self.rewrap_key(lock, enc).await.map(Some)
    }

    async fn rewrap_key(&self, lock: &Lock, enc: &EncPlan) -> S3Result<HashMap<String, String>> {
        let old_key = ParseSSECopyCustomerRequest(&self.w.shim.Header, &self.info.UserDefined).map_err(|e| self.w.fail(&e))?;
        let mut meta: HashMap<String, String> =
            self.info.UserDefined.iter().filter(|(k, _)| has_internal_prefix(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let (bucket, object) = (&self.src.bucket, &self.src.object);
        rotateKey(&self.w.state.cfg, &lock.ctx, &old_key, &enc.new_key_id, &enc.new_key, bucket, object, &mut meta, enc.kms_ctx.clone())
            .await
            .map_err(|e| self.w.fail(&e))?;
        Ok(meta)
    }

    /// The copy writes new data: the stored size, the checksum, the plan, compression, encryption.
    async fn reencrypt(&mut self, lock: &Lock, enc: &EncPlan, first: Arc<hash::Reader>) -> S3Result<(PutObjReader, CloseGuard)> {
        if (enc.source || enc.target) && !self.info.keyRotation {
            self.info.metadataOnly = false;
        }
        let size = self.target_size(enc);
        self.choose_checksum(&first).await;
        self.plan_copy(lock).await?;
        let (mut current, mut preader, guard) = self.compress_stage(lock, first)?;
        if enc.target {
            current = self.encrypt_stage(lock, enc, (&current, &mut preader), size).await?;
        }
        if enc.source {
            crypto::RemoveInternalEntries(&mut self.info.UserDefined);
        }
        self.info.Reader = Some(current);
        Ok((preader, guard))
    }

    /// The size of the stored bytes (-1: not known, a compressed stream).
    fn target_size(&self, enc: &EncPlan) -> i64 {
        match (self.compress, enc.source, enc.target) {
            (true, _, _) => -1,
            (false, false, false) => self.info.GetActualSize().unwrap_or_default(),
            (false, true, true) => ObjectInfo { Size: self.actual, ..Default::default() }.EncryptedSize(),
            (false, false, true) => self.info.EncryptedSize(),
            (false, true, false) => self.info.DecryptedSize().0,
        }
    }

    /// The checksum the destination carries: the one the client asks for, the source's (a multipart one is recomputed over
    /// the whole object), or CRC-64NVME like S3 gives every copied object.
    async fn choose_checksum(&mut self, first: &hash::Reader) {
        let asked = hash::NewChecksumHeader(&self.w.shim.Header.to_header_map());
        if asked.IsSet() {
            return self.recompute(first, asked.Base());
        }
        let stored = self.info.decryptChecksum(&self.w.state.cfg, &self.w.shim.Header).await.unwrap_or_else(|err| {
            let id = format!("copy-object-decrypt-checksums-{}{}", self.src.bucket, self.src.object);
            encLogOnceIf(&self.w.cx.ctx, anyhow::anyhow!("Unable to decryptChecksum for object: {}: {err}", self.src.object), &id, &[]);
            Vec::new()
        });
        let want = hash::ChecksumFromBytes(&stored);
        match want {
            Some(w) if w.Type.IsMultipartComposite() => self.recompute(first, w.Type.Base()),
            Some(w) => self.dst_opts.WantChecksum = Some(w),
            None => self.recompute(first, hash::ChecksumCRC64NVME),
        }
    }

    fn recompute(&mut self, first: &hash::Reader, kind: hash::ChecksumType) {
        self.dst_opts.WantServerSideChecksumType = kind.clone();
        first.AddServerSideChecksumHasher(kind);
        self.dst_opts.WantChecksum = None;
    }

    /// The object layer plans where the destination goes; an in-place key rotation did that already.
    async fn plan_copy(&mut self, lock: &Lock) -> S3Result<()> {
        if self.dst_opts.copyPlan.is_some() {
            return Ok(());
        }
        let mut info = self.info.clone();
        info.metadataOnly = self.info.metadataOnly && !self.dst_opts.WantServerSideChecksumType.IsSet();
        let plan = self.w.cx.objects.prepareCopyObject(&lock.ctx, self.spec(info)).await.map_err(|e| self.w.fail(&e))?;
        self.dst_opts.copyPlan = Some(Arc::new(plan));
        Ok(())
    }

    /// The destination is compressed: the compressor reads the plain content, the checksum stays bound to it.
    fn compress_stage(&mut self, lock: &Lock, first: Arc<hash::Reader>) -> S3Result<(Arc<hash::Reader>, PutObjReader, CloseGuard)> {
        if !self.compress {
            return Ok((first.clone(), NewPutObjReader(first), CloseGuard(None)));
        }
        let (input, comp) = crate::put::compressed(&self.w, first.clone(), self.actual);
        self.dst_opts.IndexCB = comp.index;
        let stored = hash::NewReader(&lock.ctx, input.reader, -1, "", "", self.actual).map_err(|e| self.w.fail(&e))?;
        let stored = Arc::new(stored);
        let mut preader = NewPutObjReader(stored.clone());
        preader.setChecksumReader(Some(first));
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
        let (kind, _) = crypto::IsRequested(&self.w.shim.Header.to_header_map());
        let token = lock.ctx.to_token();
        let content = Box::new(ArcHashRead(current.clone()));
        let (w, key) = (&self.w, &enc.new_key);
        let (reader, object_key) =
            newEncryptReader(&w.state.cfg, &token, content, kind, &enc.new_key_id, key, &w.bucket, &w.key, &mut self.enc_meta, enc.kms_ctx.clone())
                .await
                .map_err(|e| w.fail(&e))?;
        let stream = Chain::wrap(reader, current.clone()).boxed();
        let sealed = hash::NewReader(&lock.ctx, stream, size, "", "", self.actual).map_err(|e| w.fail(&e))?;
        let sealed = Arc::new(sealed);
        preader.WithEncryption(sealed.clone(), &object_key).map_err(|e| w.fail(&e))?;
        seal_options_index(&mut self.dst_opts, &object_key);
        self.dst_opts.EncryptFn = Some(metadataEncrypter(object_key));
        Ok(sealed)
    }
}
