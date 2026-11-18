//! The data path of UploadPartCopy: the source bytes through the hash reader (MD5 of the plain content, the checksum the
//! upload was created with), the S2 compressor when the upload is compressed and the part encryptor when it is encrypted.
use crate::chain::{index_fn, seal_index, ArcHashRead, Chain, CloseGuard, CloserRead, IndexFn};
use crate::copy_part::Span;
use crate::copy_src::SourceReader;
use crate::errors::from_code;
use crate::part::{object_key, part_nonce};
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{multipart_checksum_type, new_s2_compress_reader, prepare_multipart_checksum_reader, ObjectInfoEncRange};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, etag, hash};
use s3lite_services::sio;
use s3lite_types::cmd::{MultipartInfo, ObjectInfo};
use s3lite_types::reloc::api_errors::ERR_SSE_MULTIPART_ENCRYPTED;
use s3lite_types::reloc::readers::{new_put_obj_reader, PutObjReader};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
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
    pub(crate) fn build(writer: &Write, source: &SourceReader, span: &Span, mi: &MultipartInfo) -> S3Result<Stage> {
        let ud = &mi.user_defined;
        let md5 = etag::new_reader(writer.cx.ctx.to_token(), Box::new(source.clone()), etag::ETag::default(), &[]);
        let first = hash::new_reader(&writer.cx.ctx, Box::new(hash::EtagReader(md5)), hash::Options { size: span.length, actual_size: span.length, ..Default::default() });
        let first = Arc::new(first.map_err(|error| writer.fail(&error))?);
        let checksum = multipart_checksum_type(ud).1;
        if checksum {
            prepare_multipart_checksum_reader(&first, ud, &writer.bucket, &writer.key).map_err(|error| writer.fail(&error))?;
        }
        let compressed = ud.contains_key(&format!("{RESERVED_METADATA_PREFIX}compression"));
        let (reader, index, guard) = if compressed { compress(writer, &first, span, crypto::is_encrypted(ud).1)? } else { (first.clone(), None, CloseGuard(None)) };
        let mut preader = new_put_obj_reader(reader.clone());
        preader.set_checksum_reader(checksum.then(|| first.clone()));
        Ok(Stage { reader, preader, index, key: crypto::ObjectKey::default(), compressed, _guard: guard })
    }

    /// An encrypted upload encrypts its parts with keys derived from the object key; SSE-C parts need the client key again.
    pub(crate) async fn encrypt(&mut self, writer: &Write, ids: (&str, i32), mi: &MultipartInfo, destination: &mut ObjectOptions) -> S3Result<()> {
        let ud = &mi.user_defined;
        if !crypto::is_encrypted(ud).1 {
            return Ok(());
        }
        let ssec = crypto::SSEC.is_requested(&writer.head.headers);
        if (!ssec && crypto::SSEC.is_encrypted(ud)) || (ssec && crypto::S3.is_encrypted(ud)) {
            return Err(from_code(ERR_SSE_MULTIPART_ENCRYPTED));
        }
        self.key = object_key(writer, ud).await?;
        let stream = self.encryptor(writer, ids)?;
        let size = if self.compressed { -1 } else { ObjectInfo { size: self.length(), ..Default::default() }.encrypted_size() };
        let sealed = hash::new_reader(&writer.cx.ctx, stream, hash::Options { size, actual_size: self.length(), ..Default::default() }).map_err(|error| writer.fail(&error))?;
        self.reader = Arc::new(sealed);
        self.preader.with_encryption(self.reader.clone(), &self.key).map_err(|error| writer.fail(&error))?;
        if let Some(cb) = destination.index_cb.take() {
            destination.index_cb = Some(seal_index(self.key.clone(), cb));
        }
        Ok(())
    }

    fn encryptor(&self, writer: &Write, (upload_id, part_id): (&str, i32)) -> S3Result<Box<dyn hash::AnyReader>> {
        let config = sio::Config {
            key: self.key.derive_part_key(part_id as u32).to_vec(),
            nonce: Some(part_nonce(upload_id, part_id)),
            ..Default::default()
        };
        let reader = sio::encrypt_reader(ArcHashRead(self.reader.clone()), config).map_err(|error| writer.fail(&error))?;
        Ok(Chain::wrap(reader, self.reader.clone()).boxed())
    }

    /// The plain length of the part (what the hash reader of the content was told).
    fn length(&self) -> i64 {
        self.reader.actual_size()
    }
}

/// The compressor over the verified plain content; what it hands on is of unknown size, its ETag is the content's.
fn compress(writer: &Write, first: &Arc<hash::Reader>, span: &Span, encrypted: bool) -> S3Result<(Arc<hash::Reader>, Option<IndexFn>, CloseGuard)> {
    let wants_encryption = crypto::requested(&writer.head.headers) || encrypted;
    let (s2c, cb) = new_s2_compress_reader(Box::new(hash::ArcReaderIo(first.clone())), span.length, wants_encryption);
    let s2c: Arc<dyn s3lite_rt::io::ReadCloser> = Arc::from(s2c);
    let stream = Chain::wrap(Box::new(CloserRead(s2c.clone())), first.clone()).boxed();
    let stored = hash::new_reader(&writer.cx.ctx, stream, hash::Options { size: -1, actual_size: span.length, ..Default::default() }).map_err(|error| writer.fail(&error))?;
    Ok((Arc::new(stored), Some(index_fn(cb)), CloseGuard(Some(s2c))))
}
