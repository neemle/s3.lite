//! PORT OF go-src/internal/crypto/sse.go (130 lines)
#![warn(unused_must_use)]
use super::*;
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::*;
use crate::internal::logger;
use crate::sio;
use tokio::io::{AsyncRead, AsyncWrite};

// SealAlgorithm is the encryption/sealing algorithm used to derive & seal
// the key-encryption-key and to en/decrypt the object data.
pub const SEAL_ALGORITHM: &str = "DAREv2-HMAC-SHA256";

// InsecureSealAlgorithm is the legacy encryption/sealing algorithm used
// to derive & seal the key-encryption-key and to en/decrypt the object data.
// This algorithm should not be used for new objects because its key derivation
// is not optimal. See: upstream issue 6121
pub const INSECURE_SEAL_ALGORITHM: &str = "DARE-SHA256";

// Type represents an AWS SSE type:
//   - SSE-C
//   - SSE-S3
//   - SSE-KMS
pub trait Type: Send + Sync {
    // fmt.Stringer
    fn string(&self) -> String;

    fn is_requested(&self, headers: &http::HeaderMap) -> bool;
    fn is_encrypted(&self, metadata: &HashMap<String, String>) -> bool;
}

// IsRequested returns true and the SSE Type if the HTTP headers
// indicate that some form server-side encryption is requested.
//
// If no SSE headers are present then IsRequested returns false
// and no Type.
pub fn is_requested(headers: &http::HeaderMap) -> (Option<&'static dyn Type>, bool) {
    if S3.is_requested(headers) {
        (Some(&S3), true)
    } else if S3KMS.is_requested(headers) {
        (Some(&S3KMS), true)
    } else if SSEC.is_requested(headers) {
        (Some(&SSEC), true)
    } else {
        (None, false)
    }
}

// Requested returns whether any type of encryption is requested.
pub fn requested(headers: &http::HeaderMap) -> bool {
    S3.is_requested(headers) || S3KMS.is_requested(headers) || SSEC.is_requested(headers)
}

// checkKeyPairConsistent fails if only one of the KMS key ID and the sealed KMS data key is present.
//
// There are two possibilities:
// - We use a KMS -> There must be a key ID and a KMS data key.
// - We use a K/V -> There must be no key ID and no KMS data key.
// Otherwise, the metadata is corrupted.
fn check_key_pair_consistent(id_present: bool, kms_key_present: bool) -> Result<()> {
    if !id_present && kms_key_present {
        return Err(errorf("The object metadata is missing the internal KMS key-ID for SSE-S3".to_string()).into());
    }
    if id_present && !kms_key_present {
        return Err(errorf("The object metadata is missing the internal sealed KMS data key for SSE-S3".to_string()).into());
    }
    Ok(())
}

// decodeSealedKey checks whether the extracted IV, algorithm and sealed key are well-formed
// and assembles them into a SealedKey. The domain names the SSE type in the error text.
fn decode_sealed_key(b64_iv: &str, algorithm: &str, b64_sealed_key: &str, domain: &str) -> Result<SealedKey> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let iv = match b64.decode(b64_iv) {
        Ok(iv) if iv.len() == 32 => iv,
        _ => return Err(anyhow::Error::new(SseError::InvalidInternalIV).into()),
    };
    if algorithm != SEAL_ALGORITHM {
        return Err(anyhow::Error::new(SseError::InvalidInternalSealAlgorithm).into());
    }
    let encrypted_key = match b64.decode(b64_sealed_key) {
        Ok(k) if k.len() == 64 => k,
        _ => return Err(errorf(format!("The internal sealed key for {} is invalid", domain)).into()),
    };
    let mut sealed_key = SealedKey::default();
    sealed_key.algorithm = algorithm.to_string();
    sealed_key.iv.copy_from_slice(&iv);
    sealed_key.key.copy_from_slice(&encrypted_key);
    Ok(sealed_key)
}

// parseSealedMetadata extracts all sealing related values (IV, algorithm, the sealed key stored
// under sealedKeyName, and the optional KMS key ID / sealed KMS data key pair) from the object
// metadata and checks whether they are well-formed. The domain names the SSE type in error texts.
pub(super) fn parse_sealed_metadata(metadata: &HashMap<String, String>, sealed_key_name: &str, domain: &str) -> Result<(String, Vec<u8>, SealedKey)> {
    use base64::Engine as _;
    // Extract all required values from object metadata
    let Some(b64_iv) = metadata.get(META_IV) else {
        return Err(anyhow::Error::new(SseError::MissingInternalIV).into());
    };
    let Some(algorithm) = metadata.get(META_ALGORITHM) else {
        return Err(anyhow::Error::new(SseError::MissingInternalSealAlgorithm).into());
    };
    let Some(b64_sealed_key) = metadata.get(sealed_key_name) else {
        return Err(errorf("The object metadata is missing the internal sealed key for SSE-S3".to_string()).into());
    };
    let key_id_opt = metadata.get(META_KEY_ID);
    let b64_kms_sealed_key_opt = metadata.get(META_DATA_ENCRYPTION_KEY);
    check_key_pair_consistent(key_id_opt.is_some(), b64_kms_sealed_key_opt.is_some())?;

    let sealed_key = decode_sealed_key(b64_iv, algorithm, b64_sealed_key, domain)?;
    let kms_key = match b64_kms_sealed_key_opt {
        // We are using a KMS -> parse the sealed KMS data key.
        Some(b64) => match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(k) => k,
            Err(_) => return Err(errorf(format!("The internal sealed KMS data key for {} is invalid", domain)).into()),
        },
        None => Vec::new(),
    };
    Ok((key_id_opt.cloned().unwrap_or_default(), kms_key, sealed_key))
}

impl SsecCopy {
    // UnsealObjectKey extracts and decrypts the sealed object key
    // from the metadata using the SSE-Copy client key of the HTTP headers
    // and returns the decrypted object key.
    pub fn unseal_object_key(&self, headers: &http::HeaderMap, metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
        let client_key = self.parse_http(headers)?;
        unseal_stored_object_key(&client_key[..], metadata, bucket, object)
    }
}

// unsealObjectKey decrypts and returns the sealed object key
// from the metadata using the SSE-C client key.
pub(crate) fn unseal_stored_object_key(client_key: &[u8], metadata: &HashMap<String, String>, bucket: &str, object: &str) -> Result<ObjectKey> {
    let mut key = ObjectKey::default();
    let sealed_key = SSEC.parse_metadata(metadata)?;
    key.unseal(client_key, &sealed_key, &SSEC.string(), ObjectPath { bucket, object })?;
    Ok(key)
}

// EncryptSinglePart encrypts an io.Reader which must be the
// body of a single-part PUT request.
pub fn encrypt_single_part(reader: Box<dyn AsyncRead + Send + Unpin>, key: ObjectKey) -> Box<dyn AsyncRead + Send + Unpin> {
    match sio::encrypt_reader(reader, sio::Config { min_version: sio::VERSION20, key: key.0.to_vec(), ..Default::default() }) {
        Ok(encrypted) => encrypted,
        Err(_) => {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow!("Unable to encrypt io.Reader using object key"), &[]);
            unreachable!()
        }
    }
}

// EncryptMultiPart encrypts an io.Reader which must be the body of
// multi-part PUT request. It derives an unique encryption key from
// the partID and the object key.
pub fn encrypt_multi_part(reader: Box<dyn AsyncRead + Send + Unpin>, part_id: i32, key: ObjectKey) -> Box<dyn AsyncRead + Send + Unpin> {
    let part_key = key.derive_part_key(part_id as u32);
    encrypt_single_part(reader, ObjectKey(part_key))
}

// DecryptSinglePart decrypts an io.Writer which must an object
// uploaded with the single-part PUT API. The offset and length
// specify the requested range.
pub fn decrypt_single_part(w: Box<dyn AsyncWrite + Send + Unpin>, offset: i64, length: i64, key: ObjectKey) -> Box<dyn AsyncWrite + Send + Unpin> {
    const PAYLOAD_SIZE: i64 = 1 << 16; // DARE 2.0
    let w = AsyncLimitWriter { w, skip_bytes: offset % PAYLOAD_SIZE, w_limit: length };

    match sio::decrypt_writer(w, sio::Config { key: key.0.to_vec(), ..Default::default() }) {
        Ok(dec_writer) => dec_writer,
        Err(_) => {
            logger::critical_if(&GLOBAL_CONTEXT, anyhow!("Unable to decrypt io.Writer using object key"), &[]);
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
                    Some(k) => k.string() == Type::string(other),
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
                self.string() == Type::string(other)
            }
        }
    )*};
}
impl_type_eq!(Sses3, Ssekms, Ssec);

// asyncLimitWriter is the AsyncWrite flavor of ioutil.LimitWriter: it writes up to wLimit bytes to the
// underlying writer after skipping the first skipBytes bytes; the rest is silently discarded.
struct AsyncLimitWriter {
    w: Box<dyn AsyncWrite + Send + Unpin>,
    skip_bytes: i64,
    w_limit: i64,
}

impl AsyncWrite for AsyncLimitWriter {
    fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        use std::task::Poll;
        let this = &mut *self;
        let n = buffer.len();
        let skip = this.skip_bytes.max(0) as usize;
        if skip >= n {
            this.skip_bytes -= n as i64;
            return Poll::Ready(Ok(n));
        }
        if this.w_limit <= 0 {
            this.skip_bytes = 0;
            return Poll::Ready(Ok(n));
        }
        let payload = &buffer[skip..];
        let take = std::cmp::min(payload.len() as i64, this.w_limit) as usize;
        match std::pin::Pin::new(&mut this.w).poll_write(cx, &payload[..take]) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => Poll::Ready(Err(error)),
            Poll::Ready(Ok(written)) => {
                this.skip_bytes = 0;
                this.w_limit -= written as i64;
                if written == take && take < payload.len() {
                    // limit reached: discard the remainder
                    return Poll::Ready(Ok(n));
                }
                Poll::Ready(Ok(skip + written))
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
