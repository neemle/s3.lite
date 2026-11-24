//! The reader chain of the write pipeline: the hash reader, the S2 compressor and the encryptor wrap each other as blocking
//! `Read`s; the chain keeps the ETag source (`etag::Tagger`) of the innermost content reader so the object layer reports the
//! MD5 of the client's bytes whatever sits between.
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_rt::io;
use s3lite_services::internal::{crypto, etag, hash};
use s3lite_services::cmd::compression_index_encrypter;
use s3lite_ctx::Ctx;
use std::sync::Arc;

pub(crate) type IndexFn = Arc<dyn Fn() -> Vec<u8> + Send + Sync>;

/// A shared hash reader as a blocking `std::io::Read` (the reader serializes reads on its own mutex).
pub(crate) struct ArcHashRead(pub Arc<hash::Reader>);

impl std::io::Read for ArcHashRead {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_shared(buffer)
    }
}

/// The hash reader as the ETag source of the stream it wraps.
struct HashTagger(Arc<hash::Reader>);

impl etag::Tagger for HashTagger {
    fn e_tag(&self) -> etag::ETag {
        self.0.e_tag()
    }
}

/// A shared compressor (`ReadCloser`) as a blocking `std::io::Read`.
pub(crate) struct CloserRead(pub Arc<dyn io::ReadCloser>);

impl std::io::Read for CloserRead {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read_into(buffer).map_err(std::io::Error::other)
    }
}

/// One reader of the upload pipeline: a blocking `Read` plus the ETag source of the content it carries.
pub(crate) struct Chain {
    reader: Box<dyn std::io::Read + Send>,
    tag: Option<Arc<dyn etag::Tagger + Send + Sync>>,
}

impl Chain {
    /// `wrapped` is the stream, the ETag is the one `content` computes (etag.Wrap).
    pub(crate) fn wrap(wrapped: Box<dyn std::io::Read + Send>, content: Arc<hash::Reader>) -> Chain {
        Chain { reader: wrapped, tag: Some(Arc::new(HashTagger(content))) }
    }

    pub(crate) fn boxed(self) -> Box<dyn hash::AnyReader> {
        Box::new(self)
    }
}

impl std::io::Read for Chain {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.reader.read(buffer)
    }
}

impl hash::AnyReader for Chain {
    fn is_tagger(&self) -> bool {
        self.tag.is_some()
    }

    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        self.tag.as_ref().map(|tagger| tagger.e_tag())
    }
}

/// `ObjectOptions.IndexCB` is a shared `Fn`; the compressor hands out an `FnMut` box.
pub(crate) fn index_fn(cb: Box<dyn FnMut() -> Vec<u8> + Send>) -> IndexFn {
    let cb = std::sync::Mutex::new(cb);
    Arc::new(move || (cb.lock().unwrap())())
}

/// The compression index sealed with the object key (what the encryptor does to a compressed object).
pub(crate) fn seal_index(key: crypto::ObjectKey, cb: IndexFn) -> IndexFn {
    let boxed: Box<dyn FnMut() -> Vec<u8> + Send> = Box::new(move || cb());
    index_fn(compression_index_encrypter(key, boxed))
}

/// Seals the compression index of the options when the object is encrypted.
pub(crate) fn seal_options_index(options: &mut ObjectOptions, key: &crypto::ObjectKey) {
    if let Some(cb) = options.index_cb.take() {
        options.index_cb = Some(seal_index(key.clone(), cb));
    }
}

/// Closes the compressor when the write ends, whatever way it ends (the compressor owns a task that must be stopped).
pub(crate) struct CloseGuard(pub Option<Arc<dyn io::ReadCloser>>);

impl Drop for CloseGuard {
    fn drop(&mut self) {
        if let Some(reader) = self.0.as_ref() {
            let _ = reader.close();
        }
    }
}

/// The hash reader over `source`. The digests it is given (the Content-MD5 and the payload hash) were checked with the request,
/// and the sizes of the stages of a write agree, so it cannot refuse them.
pub(crate) fn hash_reader(ctx: &Ctx, source: Box<dyn hash::AnyReader>, options: hash::Options) -> hash::Reader {
    hash::new_reader(ctx, source, options).expect("the digests and sizes of a write were checked before its reader is made")
}
