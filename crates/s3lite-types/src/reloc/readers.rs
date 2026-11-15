//! `PutObjReader` and `GetObjectReader`: the readers an object PUT / GET passes between the S3 API layer and the object
//! layer (W3 relocation R2, `cmd::object_api_utils` re-exports them).
//!
//! `GetObjectReader` carries the object info of what it reads; `ObjectInfo` still lives in the root crate, so the struct
//! is generic over it (`GetObjectReader<OI>`) and the root names `GetObjectReader<ObjectInfo>` through a type alias.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use rand::RngCore;
use s3lite_crypto::internal::crypto;
use s3lite_gostd::vendor::io;
use s3lite_hash::internal::hash;
use std::collections::HashMap;
use std::sync::Arc;

// GetObjectReader is a type that wraps a reader with a lock to
// provide a ReadCloser interface that unlocks on Close().
// `OI` is the object-info type (the root crate instantiates it with `ObjectInfo`, see `cmd::GetObjectReader`; it can be
// the plain type here once ObjectInfo lives in this crate).
pub struct GetObjectReader<OI = ()> {
    // embedded io.Reader
    pub Reader: Box<dyn io::Reader>,
    pub ObjInfo: OI,
    pub cleanUpFns: Vec<Box<dyn FnOnce() + Send>>,
    pub once: std::sync::Once,
}

impl<OI> GetObjectReader<OI> {
    // WithCleanupFuncs sets additional cleanup functions to be called when closing
    // the GetObjectReader.
    pub fn WithCleanupFuncs(&mut self, fns: Vec<Box<dyn FnOnce() + Send>>) -> &mut Self {
        self.cleanUpFns.extend(fns);
        self
    }
}

impl<OI> GetObjectReader<OI> {
    // Close - calls the cleanup actions in reverse order
    pub fn Close(&mut self) -> Result<()> {
        // sync.Once is used here to ensure that Close() is
        // idempotent.
        let fns = &mut self.cleanUpFns;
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
    pub Reader: Option<Arc<hash::Reader>>,
    pub rawReader: Option<Arc<hash::Reader>>, // original data stream used for ETag calculation
    pub checksumReader: Option<Arc<hash::Reader>>, // logical plaintext stream used for S3 checksum calculation
    pub sealMD5Fn: Option<SealMD5CurrFn>,
}

impl PutObjReader {
    // Size returns the absolute number of bytes the Reader
    // will return during reading. It returns -1 for unlimited
    // data.
    pub fn Size(&self) -> i64 {
        self.Reader.as_ref().unwrap().Size()
    }

    // MD5CurrentHexString returns the current MD5Sum or encrypted MD5Sum
    // as a hex encoded string
    pub fn MD5CurrentHexString(&self) -> String {
        let mut md5sumCurr = self.rawReader.as_ref().unwrap().MD5Current();
        let mut appendHyphen = false;
        // md5sumcurr is not empty in two scenarios
        // - server is running in strict compatibility mode
        // - client set Content-Md5 during PUT operation
        if md5sumCurr.len() == 0 {
            // md5sumCurr is only empty when we are running
            // in non-compatibility mode.
            md5sumCurr = vec![0u8; 16];
            rand::thread_rng().fill_bytes(&mut md5sumCurr);
            appendHyphen = true;
        }
        if let Some(f) = self.sealMD5Fn.as_ref() {
            md5sumCurr = f(&md5sumCurr);
        }
        if appendHyphen {
            // Make sure to return etag string upto 32 length, for SSE
            // requests ETag might be longer and the code decrypting the
            // ETag ignores ETag in multipart ETag form i.e <hex>-N
            return format!("{}-1", &hex::encode(&md5sumCurr)[..32]);
        }
        hex::encode(&md5sumCurr)
    }

    // WithEncryption sets up encrypted reader and the sealing for content md5sum
    // using objEncKey. Unsealed md5sum is computed from the rawReader setup when
    // NewPutObjReader was called. It returns an error if called on an uninitialized
    // PutObjReader.
    pub fn WithEncryption(
        &mut self,
        encReader: Arc<hash::Reader>,
        objEncKey: &crypto::ObjectKey,
    ) -> Result<&mut Self> {
        if self.Reader.is_none() {
            return Err(anyhow::anyhow!("put-object reader uninitialized"));
        }
        self.Reader = Some(encReader);
        self.sealMD5Fn = Some(sealETagFn(objEncKey.clone()));
        Ok(self)
    }
}

impl PutObjReader {
    // setChecksumReader sets the logical plaintext reader used for S3 checksums.
    // It can differ from rawReader when the storage stream is compressed.
    pub fn setChecksumReader(&mut self, r: Option<Arc<hash::Reader>>) {
        if r.is_some() {
            self.checksumReader = r;
        }
    }

    // contentChecksumType returns the effective client-provided or server-computed
    // checksum type for the logical plaintext stream.
    pub fn contentChecksumType(&self) -> hash::ChecksumType {
        let checksumReader = match self.checksumReader.as_ref() {
            None => return hash::ChecksumNone,
            Some(r) => r,
        };
        let t = checksumReader.ContentCRCType();
        if t.IsSet() {
            return t;
        }
        checksumReader.ServerSideChecksumType()
    }

    // contentChecksum returns the effective checksum for part metadata. A
    // client-provided checksum takes precedence; server computation is only a
    // fallback when the client omitted one.
    pub fn contentChecksum(&self) -> Option<HashMap<String, String>> {
        let checksumReader = match self.checksumReader.as_ref() {
            None => return None,
            Some(r) => r,
        };
        if let Some(checksum) = checksumReader.ContentCRC() {
            return Some(checksum);
        }
        if let Some(checksum) = checksumReader.ServerSideChecksumResult() {
            if checksum.Valid() {
                let mut m = HashMap::new();
                m.insert(checksum.Type.String(), checksum.Encoded.clone());
                return Some(m);
            }
        }
        None
    }

    // RawServerSideChecksumResult returns the ServerSideChecksumResult from the
    // logical plaintext checksum reader, since the PutObjReader might contain
    // compressed or encrypted data and thus any checksum from that would be incorrect.
    pub fn RawServerSideChecksumResult(&self) -> Option<hash::Checksum> {
        if let Some(checksumReader) = self.checksumReader.as_ref() {
            return checksumReader.ServerSideChecksumResult();
        }
        None
    }
}

// NewPutObjReader returns a new PutObjReader. It uses given hash.Reader's
// MD5Current method to construct md5sum when requested downstream.
pub fn NewPutObjReader(rawReader: Arc<hash::Reader>) -> PutObjReader {
    PutObjReader {
        Reader: Some(rawReader.clone()),
        rawReader: Some(rawReader.clone()),
        checksumReader: Some(rawReader),
        sealMD5Fn: None,
    }
}

pub fn sealETag(encKey: crypto::ObjectKey, md5CurrSum: &[u8]) -> Vec<u8> {
    let emptyKey = [0u8; 32];
    if encKey.0[..] == emptyKey[..] {
        return md5CurrSum.to_vec();
    }
    encKey.SealETag(md5CurrSum)
}

pub fn sealETagFn(key: crypto::ObjectKey) -> SealMD5CurrFn {
    let fn_: SealMD5CurrFn = Box::new(move |md5sumcurr: &[u8]| sealETag(key.clone(), md5sumcurr));
    fn_
}

// GetObjectReader embeds an io.Reader: it is an io.Reader itself.
#[async_trait::async_trait]
impl<OI: Send> io::Reader for GetObjectReader<OI> {
    async fn Read(&mut self, p: &mut [u8]) -> Result<usize> {
        self.Reader.Read(p).await
    }
}
