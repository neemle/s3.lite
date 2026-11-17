//! PORT OF go-src/internal/crypto/sse.go (130 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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

    fn IsRequested(&self, h: &http::HeaderMap) -> bool;
    fn IsEncrypted(&self, metadata: &HashMap<String, String>) -> bool;
}

// IsRequested returns true and the SSE Type if the HTTP headers
// indicate that some form server-side encryption is requested.
//
// If no SSE headers are present then IsRequested returns false
// and no Type.
pub fn IsRequested(h: &http::HeaderMap) -> (Option<&'static dyn Type>, bool) {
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
pub fn Requested(h: &http::HeaderMap) -> bool {
    S3.IsRequested(h) || S3KMS.IsRequested(h) || SSEC.IsRequested(h)
}

// checkKeyPairConsistent fails if only one of the KMS key ID and the sealed KMS data key is present.
//
// There are two possibilities:
// - We use a KMS -> There must be a key ID and a KMS data key.
// - We use a K/V -> There must be no key ID and no KMS data key.
// Otherwise, the metadata is corrupted.
fn checkKeyPairConsistent(idPresent: bool, kmsKeyPresent: bool) -> Result<()> {
    if !idPresent && kmsKeyPresent {
        return Err(Errorf("The object metadata is missing the internal KMS key-ID for SSE-S3".to_string()).into());
    }
    if idPresent && !kmsKeyPresent {
        return Err(Errorf("The object metadata is missing the internal sealed KMS data key for SSE-S3".to_string()).into());
    }
    Ok(())
}

// decodeSealedKey checks whether the extracted IV, algorithm and sealed key are well-formed
// and assembles them into a SealedKey. The domain names the SSE type in the error text.
fn decodeSealedKey(b64IV: &str, algorithm: &str, b64SealedKey: &str, domain: &str) -> Result<SealedKey> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let iv = match b64.decode(b64IV) {
        Ok(iv) if iv.len() == 32 => iv,
        _ => return Err(anyhow::Error::new(SseError::InvalidInternalIV).into()),
    };
    if algorithm != SealAlgorithm {
        return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm).into());
    }
    let encryptedKey = match b64.decode(b64SealedKey) {
        Ok(k) if k.len() == 64 => k,
        _ => return Err(Errorf(format!("The internal sealed key for {} is invalid", domain)).into()),
    };
    let mut sealedKey = SealedKey::default();
    sealedKey.Algorithm = algorithm.to_string();
    sealedKey.IV.copy_from_slice(&iv);
    sealedKey.Key.copy_from_slice(&encryptedKey);
    Ok(sealedKey)
}

// parseSealedMetadata extracts all sealing related values (IV, algorithm, the sealed key stored
// under sealedKeyName, and the optional KMS key ID / sealed KMS data key pair) from the object
// metadata and checks whether they are well-formed. The domain names the SSE type in error texts.
pub(super) fn parseSealedMetadata(metadata: &HashMap<String, String>, sealedKeyName: &str, domain: &str) -> Result<(String, Vec<u8>, SealedKey)> {
    use base64::Engine as _;
    // Extract all required values from object metadata
    let Some(b64IV) = metadata.get(MetaIV) else {
        return Err(anyhow::Error::new(SseError::MissingInternalIV).into());
    };
    let Some(algorithm) = metadata.get(MetaAlgorithm) else {
        return Err(anyhow::Error::new(SseError::MissingInternalSealAlgorithm).into());
    };
    let Some(b64SealedKey) = metadata.get(sealedKeyName) else {
        return Err(Errorf("The object metadata is missing the internal sealed key for SSE-S3".to_string()).into());
    };
    let keyID_opt = metadata.get(MetaKeyID);
    let b64KMSSealedKey_opt = metadata.get(MetaDataEncryptionKey);
    checkKeyPairConsistent(keyID_opt.is_some(), b64KMSSealedKey_opt.is_some())?;

    let sealedKey = decodeSealedKey(b64IV, algorithm, b64SealedKey, domain)?;
    let kmsKey = match b64KMSSealedKey_opt {
        // We are using a KMS -> parse the sealed KMS data key.
        Some(b64) => match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(k) => k,
            Err(_) => return Err(Errorf(format!("The internal sealed KMS data key for {} is invalid", domain)).into()),
        },
        None => Vec::new(),
    };
    Ok((keyID_opt.cloned().unwrap_or_default(), kmsKey, sealedKey))
}

impl ssecCopy {
    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-Copy client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn UnsealObjectKey(&self, h: &http::HeaderMap, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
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
