//! `PutObjReader` and `GetObjectReader`: the readers an object PUT / GET passes between the S3 API layer and the object
//! layer (W3 relocation R2, `cmd::object_api_utils` re-exports them).
//!
//! `GetObjectReader` carries the `ObjectInfo` of what it reads (the type lives in this crate since W3 phase 2).
#![warn(unused_must_use)]
use crate::cmd::ObjectInfo;
use anyhow::anyhow;
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use rand::Rng;
use s3lite_crypto::internal::crypto;
use tokio::io::{AsyncRead, ReadBuf};
use s3lite_hash::internal::hash;
use std::collections::HashMap;
use std::sync::Arc;

// GetObjectReader is a type that wraps a reader with a lock to
// provide a ReadCloser interface that unlocks on Close().
pub struct GetObjectReader {
    // embedded io.Reader
    pub reader: Box<dyn AsyncRead + Send + Unpin>,
    pub obj_info: ObjectInfo,
    pub clean_up_fns: Vec<Box<dyn FnOnce() + Send>>,
    pub once: std::sync::Once,
}

impl GetObjectReader {
    // WithCleanupFuncs sets additional cleanup functions to be called when closing
    // the GetObjectReader.
    pub fn with_cleanup_funcs(&mut self, fns: Vec<Box<dyn FnOnce() + Send>>) -> &mut Self {
        self.clean_up_fns.extend(fns);
        self
    }
}

impl GetObjectReader {
    // Close - calls the cleanup actions in reverse order
    pub fn close(&mut self) -> Result<()> {
        // sync.Once is used here to ensure that Close() is
        // idempotent.
        let fns = &mut self.clean_up_fns;
        self.once.call_once(|| {
            for f in std::mem::take(fns).into_iter().rev() {
                f();
            }
        });
        Ok(())
    }
}

// SealMD5CurrFn seals md5sum with object encryption key and returns sealed
// md5sum
pub type SealMD5CurrFn = Box<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

// PutObjReader is a type that wraps sio.EncryptReader and
// underlying hash.Reader in a struct
pub struct PutObjReader {
    // embedded *hash.Reader: actual data stream
    pub reader: Option<Arc<hash::Reader>>,
    pub raw_reader: Option<Arc<hash::Reader>>, // original data stream used for ETag calculation
    pub checksum_reader: Option<Arc<hash::Reader>>, // logical plaintext stream used for S3 checksum calculation
    pub seal_md5_fn: Option<SealMD5CurrFn>,
}

impl PutObjReader {
    // Size returns the absolute number of bytes the Reader
    // will return during reading. It returns -1 for unlimited
    // data.
    pub fn size(&self) -> i64 {
        self.reader.as_ref().unwrap().size()
    }

    // MD5CurrentHexString returns the current MD5Sum or encrypted MD5Sum
    // as a hex encoded string
    pub fn md5_current_hex_string(&self) -> String {
        let mut md5sum_curr = self.raw_reader.as_ref().unwrap().md5_current();
        let mut append_hyphen = false;
        // md5sumcurr is not empty in two scenarios
        // - server is running in strict compatibility mode
        // - client set Content-Md5 during PUT operation
        if md5sum_curr.len() == 0 {
            // md5sumCurr is only empty when we are running
            // in non-compatibility mode.
            md5sum_curr = vec![0u8; 16];
            rand::rng().fill_bytes(&mut md5sum_curr);
            append_hyphen = true;
        }
        if let Some(f) = self.seal_md5_fn.as_ref() {
            md5sum_curr = f(&md5sum_curr);
        }
        if append_hyphen {
            // Make sure to return etag string upto 32 length, for SSE
            // requests ETag might be longer and the code decrypting the
            // ETag ignores ETag in multipart ETag form i.e <hex>-N
            return format!("{}-1", &hex::encode(&md5sum_curr)[..32]);
        }
        hex::encode(&md5sum_curr)
    }

    // WithEncryption sets up encrypted reader and the sealing for content md5sum
    // using objEncKey. Unsealed md5sum is computed from the rawReader setup when
    // NewPutObjReader was called. It returns an error if called on an uninitialized
    // PutObjReader.
    pub fn with_encryption(
        &mut self,
        enc_reader: Arc<hash::Reader>,
        obj_enc_key: &crypto::ObjectKey,
    ) -> Result<&mut Self> {
        if self.reader.is_none() {
            return Err(anyhow::anyhow!("put-object reader uninitialized"));
        }
        self.reader = Some(enc_reader);
        self.seal_md5_fn = Some(seal_e_tag_fn(obj_enc_key.clone()));
        Ok(self)
    }
}

impl PutObjReader {
    // setChecksumReader sets the logical plaintext reader used for S3 checksums.
    // It can differ from rawReader when the storage stream is compressed.
    pub fn set_checksum_reader(&mut self, reader: Option<Arc<hash::Reader>>) {
        if reader.is_some() {
            self.checksum_reader = reader;
        }
    }

    // contentChecksumType returns the effective client-provided or server-computed
    // checksum type for the logical plaintext stream.
    pub fn content_checksum_type(&self) -> hash::ChecksumType {
        let Some(checksum_reader) = self.checksum_reader.as_ref() else {
            return hash::CHECKSUM_NONE;
        };
        let crc_type = checksum_reader.content_crc_type();
        if crc_type.is_set() {
            return crc_type;
        }
        checksum_reader.server_side_checksum_type()
    }

    // contentChecksum returns the effective checksum for part metadata. A
    // client-provided checksum takes precedence; server computation is only a
    // fallback when the client omitted one.
    pub fn content_checksum(&self) -> Option<HashMap<String, String>> {
        let checksum_reader = self.checksum_reader.as_ref()?;
        if let Some(checksum) = checksum_reader.content_crc() {
            return Some(checksum);
        }
        // A server side result only exists when it is valid.
        let checksum = checksum_reader.server_side_checksum_result()?;
        Some(HashMap::from([(checksum.type_.string(), checksum.encoded)]))
    }

    // RawServerSideChecksumResult returns the ServerSideChecksumResult from the
    // logical plaintext checksum reader, since the PutObjReader might contain
    // compressed or encrypted data and thus any checksum from that would be incorrect.
    pub fn raw_server_side_checksum_result(&self) -> Option<hash::Checksum> {
        if let Some(checksum_reader) = self.checksum_reader.as_ref() {
            return checksum_reader.server_side_checksum_result();
        }
        None
    }
}

// NewPutObjReader returns a new PutObjReader. It uses given hash.Reader's
// MD5Current method to construct md5sum when requested downstream.
pub fn new_put_obj_reader(raw_reader: Arc<hash::Reader>) -> PutObjReader {
    PutObjReader {
        reader: Some(raw_reader.clone()),
        raw_reader: Some(raw_reader.clone()),
        checksum_reader: Some(raw_reader),
        seal_md5_fn: None,
    }
}

pub fn seal_e_tag(enc_key: crypto::ObjectKey, md5_curr_sum: &[u8]) -> Vec<u8> {
    let empty_key = [0u8; 32];
    if enc_key.0[..] == empty_key[..] {
        return md5_curr_sum.to_vec();
    }
    enc_key.seal_e_tag(md5_curr_sum)
}

pub fn seal_e_tag_fn(key: crypto::ObjectKey) -> SealMD5CurrFn {
    let fn_: SealMD5CurrFn = Box::new(move |md5sumcurr: &[u8]| seal_e_tag(key.clone(), md5sumcurr));
    fn_
}

// GetObjectReader reads through to the reader it wraps.
impl AsyncRead for GetObjectReader {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.reader).poll_read(cx, buffer)
    }
}
