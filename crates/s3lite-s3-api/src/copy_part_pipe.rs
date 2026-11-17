//! The data path of UploadPartCopy: the source bytes through the hash reader (MD5 of the plain content, the checksum the
//! upload was created with), the S2 compressor when the upload is compressed and the part encryptor when it is encrypted.
use crate::chain::{index_fn, seal_index, ArcHashRead, Chain, CloseGuard, CloserRead, IndexFn};
use crate::copy_part::Span;
use crate::copy_src::SourceReader;
use crate::errors::from_code;
use crate::part::{object_key, part_nonce};
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{multipartChecksumType, newS2CompressReader, prepareMultipartChecksumReader, ObjectInfoEncRange};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag, hash};
use s3lite_services::sio;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo};
use s3lite_types::reloc::api_errors::ErrSSEMultipartEncrypted;
use s3lite_types::reloc::readers::{NewPutObjReader, PutObjReader};
use s3lite_types::reloc::reserved::ReservedMetadataPrefix;
use s3s::S3Result;
use std::sync::Arc;

/// The streams of the part: what the object layer reads and the facts the reply needs.
pub(crate) struct Stage {
    pub reader: Arc<hash::Reader>,
    pub preader: PutObjReader,
    pub index: Option<IndexFn>,
    pub key: crypto::ObjectKey,
    /// The part is stored compressed (its stored length is not known beforehand).
    pub compressed: bool,
    pub _guard: CloseGuard,
}

impl Stage {
    /// The source through its hash reader and, for a compressed upload, the compressor.
    pub(crate) fn build(w: &Write, source: &SourceReader, span: &Span, mi: &MultipartInfo) -> S3Result<Stage> {
        let ud = &mi.UserDefined;
        let md5 = etag::NewReader(w.cx.ctx.to_token(), Box::new(source.clone()), etag::ETag::default(), &[]);
        let first = hash::NewReader(&w.cx.ctx, Box::new(hash::EtagReader(md5)), span.length, "", "", span.length);
        let first = Arc::new(first.map_err(|e| w.fail(&e))?);
        let checksum = multipartChecksumType(ud).1;
        if checksum {
            prepareMultipartChecksumReader(&first, ud, &w.bucket, &w.key).map_err(|e| w.fail(&e))?;
        }
        let compressed = ud.contains_key(&format!("{ReservedMetadataPrefix}compression"));
        let (reader, index, guard) = if compressed { compress(w, &first, span, crypto::IsEncrypted(ud).1)? } else { (first.clone(), None, CloseGuard(None)) };
        let mut preader = NewPutObjReader(reader.clone());
        preader.setChecksumReader(checksum.then(|| first.clone()));
        Ok(Stage { reader, preader, index, key: crypto::ObjectKey::default(), compressed, _guard: guard })
    }

    /// An encrypted upload encrypts its parts with keys derived from the object key; SSE-C parts need the client key again.
    pub(crate) async fn encrypt(&mut self, w: &Write, ids: (&str, i32), mi: &MultipartInfo, dst: &mut ObjectOptions) -> S3Result<()> {
        let ud = &mi.UserDefined;
        if !crypto::IsEncrypted(ud).1 {
            return Ok(());
        }
        let ssec = crypto::SSEC.IsRequested(&w.shim.Header.to_header_map());
        if (!ssec && crypto::SSEC.IsEncrypted(ud)) || (ssec && crypto::S3.IsEncrypted(ud)) {
            return Err(from_code(ErrSSEMultipartEncrypted));
        }
        self.key = object_key(w, ud).await?;
        let stream = self.encryptor(w, ids)?;
        let size = if self.compressed { -1 } else { ObjectInfo { Size: self.length(), ..Default::default() }.EncryptedSize() };
        let sealed = hash::NewReader(&w.cx.ctx, stream, size, "", "", self.length()).map_err(|e| w.fail(&e))?;
        self.reader = Arc::new(sealed);
        self.preader.WithEncryption(self.reader.clone(), &self.key).map_err(|e| w.fail(&e))?;
        if let Some(cb) = dst.IndexCB.take() {
            dst.IndexCB = Some(seal_index(self.key.clone(), cb));
        }
        Ok(())
    }

    fn encryptor(&self, w: &Write, (upload_id, part_id): (&str, i32)) -> S3Result<Box<dyn hash::AnyReader>> {
        let config = sio::Config {
            Key: self.key.DerivePartKey(part_id as u32).to_vec(),
            Nonce: Some(part_nonce(upload_id, part_id)),
            ..Default::default()
        };
        let reader = sio::EncryptReader(ArcHashRead(self.reader.clone()), config).map_err(|e| w.fail(&e))?;
        Ok(Chain::wrap(reader, self.reader.clone()).boxed())
    }

    /// The plain length of the part (what the hash reader of the content was told).
    fn length(&self) -> i64 {
        self.reader.ActualSize()
    }
}

/// The compressor over the verified plain content; what it hands on is of unknown size, its ETag is the content's.
fn compress(w: &Write, first: &Arc<hash::Reader>, span: &Span, encrypted: bool) -> S3Result<(Arc<hash::Reader>, Option<IndexFn>, CloseGuard)> {
    let wants_encryption = crypto::Requested(&w.shim.Header.to_header_map()) || encrypted;
    let (s2c, cb) = newS2CompressReader(Box::new(hash::ArcReaderIo(first.clone())), span.length, wants_encryption);
    let s2c: Arc<dyn s3lite_rt::io::ReadCloser> = Arc::from(s2c);
    let stream = Chain::wrap(Box::new(CloserRead(s2c.clone())), first.clone()).boxed();
    let stored = hash::NewReader(&w.cx.ctx, stream, -1, "", "", span.length).map_err(|e| w.fail(&e))?;
    Ok((Arc::new(stored), Some(index_fn(cb)), CloseGuard(Some(s2c))))
}
