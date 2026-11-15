//! PORT OF go-src/internal/crypto/sse.go (130 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GlobalContext;
use crate::prelude::*;
use crate::internal::ioutil;
use crate::internal::logger;
use crate::sio;
use tokio::io::{AsyncRead, AsyncWrite};

// SealAlgorithm is the encryption/sealing algorithm used to derive & seal
// the key-encryption-key and to en/decrypt the object data.
pub const SealAlgorithm: &str = "DAREv2-HMAC-SHA256";

// InsecureSealAlgorithm is the legacy encryption/sealing algorithm used
// to derive & seal the key-encryption-key and to en/decrypt the object data.
// This algorithm should not be used for new objects because its key derivation
// is not optimal. See: upstream issue 6121
pub const InsecureSealAlgorithm: &str = "DARE-SHA256";

// Type represents an AWS SSE type:
//   - SSE-C
//   - SSE-S3
//   - SSE-KMS
pub trait Type: Send + Sync {
    // fmt.Stringer
    fn String(&self) -> String;

    fn IsRequested(&self, h: &crate::vendor::net_http::Header) -> bool;
    fn IsEncrypted(&self, metadata: &HashMap<String, String>) -> bool;
}

// IsRequested returns true and the SSE Type if the HTTP headers
// indicate that some form server-side encryption is requested.
//
// If no SSE headers are present then IsRequested returns false
// and no Type.
pub fn IsRequested(h: &crate::vendor::net_http::Header) -> (Option<&'static dyn Type>, bool) {
    if S3.IsRequested(h) {
        (Some(&S3), true)
    } else if S3KMS.IsRequested(h) {
        (Some(&S3KMS), true)
    } else if SSEC.IsRequested(h) {
        (Some(&SSEC), true)
    } else {
        (None, false)
    }
}

// Requested returns whether any type of encryption is requested.
pub fn Requested(h: &crate::vendor::net_http::Header) -> bool {
    S3.IsRequested(h) || S3KMS.IsRequested(h) || SSEC.IsRequested(h)
}

impl ssecCopy {
    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-Copy client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn UnsealObjectKey(&self, h: &crate::vendor::net_http::Header, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let clientKey = self.ParseHTTP(h)?;
        unsealObjectKey(&clientKey[..], metadata, bucket, object)
    }
}

// unsealObjectKey decrypts and returns the sealed object key
// from the metadata using the SSE-C client key.
pub fn unsealObjectKey(clientKey: &[u8], metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
    let mut key = ObjectKey::default();
    let sealedKey = SSEC.ParseMetadata(metadata)?;
    key.Unseal(clientKey, &sealedKey, &SSEC.String(), bucket, object)?;
    Ok(key)
}

// EncryptSinglePart encrypts an io.Reader which must be the
// body of a single-part PUT request.
pub fn EncryptSinglePart(r: Box<dyn AsyncRead + Send + Unpin>, key: ObjectKey) -> Box<dyn AsyncRead + Send + Unpin> {
    match sio::EncryptReader(r, sio::Config { MinVersion: sio::Version20, Key: key.0.to_vec(), ..Default::default() }) {
        Ok(r) => r,
        Err(_) => {
            logger::CriticalIf(&GlobalContext, anyhow!("Unable to encrypt io.Reader using object key"), &[]);
            unreachable!()
        }
    }
}

// EncryptMultiPart encrypts an io.Reader which must be the body of
// multi-part PUT request. It derives an unique encryption key from
// the partID and the object key.
pub fn EncryptMultiPart(r: Box<dyn AsyncRead + Send + Unpin>, partID: i32, key: ObjectKey) -> Box<dyn AsyncRead + Send + Unpin> {
    let partKey = key.DerivePartKey(partID as u32);
    EncryptSinglePart(r, ObjectKey(partKey))
}

// DecryptSinglePart decrypts an io.Writer which must an object
// uploaded with the single-part PUT API. The offset and length
// specify the requested range.
pub fn DecryptSinglePart(w: Box<dyn AsyncWrite + Send + Unpin>, offset: i64, length: i64, key: ObjectKey) -> Box<dyn AsyncWrite + Send + Unpin> {
    const PayloadSize: i64 = 1 << 16; // DARE 2.0
    let w = asyncLimitWriter { w, skipBytes: offset % PayloadSize, wLimit: length };

    match sio::DecryptWriter(w, sio::Config { Key: key.0.to_vec(), ..Default::default() }) {
        Ok(decWriter) => decWriter,
        Err(_) => {
            logger::CriticalIf(&GlobalContext, anyhow!("Unable to decrypt io.Writer using object key"), &[]);
            unreachable!()
        }
    }
}

// Go compares the `Type` interface value against the package level singletons
// (`kind == crypto.S3`); here the interface value is `Option<&dyn Type>` and the singletons are
// distinct unit structs, so equality is "same variant" (compared through Type.String()).
macro_rules! impl_type_eq {
    ($($t:ty),* $(,)?) => {$(
        impl<'a> PartialEq<$t> for Option<&'a dyn Type> {
            fn eq(&self, other: &$t) -> bool {
                match self {
                    Some(k) => k.String() == Type::String(other),
                    None => false,
                }
            }
        }
        impl<'a> PartialEq<Option<&'a dyn Type>> for $t {
            fn eq(&self, other: &Option<&'a dyn Type>) -> bool {
                other == self
            }
        }
        impl<'a> PartialEq<$t> for &'a dyn Type {
            fn eq(&self, other: &$t) -> bool {
                self.String() == Type::String(other)
            }
        }
    )*};
}
impl_type_eq!(sses3, ssekms, ssec);

// asyncLimitWriter is the AsyncWrite flavor of ioutil.LimitWriter: it writes up to wLimit bytes to the
// underlying writer after skipping the first skipBytes bytes; the rest is silently discarded.
struct asyncLimitWriter {
    w: Box<dyn AsyncWrite + Send + Unpin>,
    skipBytes: i64,
    wLimit: i64,
}

impl AsyncWrite for asyncLimitWriter {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        use std::task::Poll;
        let this = &mut *self;
        let n = buf.len();
        let skip = this.skipBytes.max(0) as usize;
        if skip >= n {
            this.skipBytes -= n as i64;
            return Poll::Ready(Ok(n));
        }
        if this.wLimit <= 0 {
            this.skipBytes = 0;
            return Poll::Ready(Ok(n));
        }
        let p = &buf[skip..];
        let take = std::cmp::min(p.len() as i64, this.wLimit) as usize;
        match std::pin::Pin::new(&mut this.w).poll_write(cx, &p[..take]) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Ready(Ok(m)) => {
                this.skipBytes = 0;
                this.wLimit -= m as i64;
                if m == take && take < p.len() {
                    // limit reached: discard the remainder
                    return Poll::Ready(Ok(n));
                }
                Poll::Ready(Ok(skip + m))
            }
        }
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.w).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.w).poll_shutdown(cx)
    }
}
