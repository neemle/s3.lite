//! github.com/minio/minio-go/v7/pkg/encrypt -- server side encryption descriptors.
//!
//! Go models `ServerSide` as an interface; call sites compare (`!=`), clone and store it in
//! `Option<ServerSide>`, so it is a closed enum here.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use base64::Engine as _;

pub const SseGenericHeader: &str = "X-Amz-Server-Side-Encryption";
pub const SseKmsKeyID: &str = "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id";
pub const SseEncryptionContext: &str = "X-Amz-Server-Side-Encryption-Context";
pub const SseCustomerAlgorithm: &str = "X-Amz-Server-Side-Encryption-Customer-Algorithm";
pub const SseCustomerKey: &str = "X-Amz-Server-Side-Encryption-Customer-Key";
pub const SseCustomerKeyMD5: &str = "X-Amz-Server-Side-Encryption-Customer-Key-Md5";
pub const SseCopyCustomerAlgorithm: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Algorithm";
pub const SseCopyCustomerKey: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key";
pub const SseCopyCustomerKeyMD5: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key-Md5";

// Type is the type of server-side-encryption
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    // SSEC represents server-side-encryption with customer provided keys
    SSEC,
    // KMS represents server-side-encryption with managed keys
    KMS,
    // S3 represents server-side-encryption with object-keys
    S3,
}

impl Type {
    pub fn String(&self) -> &'static str {
        match self {
            Type::SSEC => "SSE-C",
            Type::KMS => "KMS",
            Type::S3 => "S3",
        }
    }
}

pub const SSEC: Type = Type::SSEC;
pub const KMS: Type = Type::KMS;
pub const S3: Type = Type::S3;

// ServerSide is a form of S3 server-side-encryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerSide {
    // SSE-S3 (AES256)
    S3,
    // SSE-KMS: key id (may be empty = default key) and the base64(JSON) encoded encryption context.
    Kms { keyID: String, context: Option<String> },
    // SSE-C: customer provided 256 bit key.
    C { key: Vec<u8> },
    // SSE-C used as the *source* of a copy operation.
    CCopy { key: Vec<u8> },
}

impl ServerSide {
    // Type returns the server-side-encryption method.
    pub fn Type(&self) -> Type {
        match self {
            ServerSide::S3 => Type::S3,
            ServerSide::Kms { .. } => Type::KMS,
            ServerSide::C { .. } | ServerSide::CCopy { .. } => Type::SSEC,
        }
    }

    // GetKeyID returns the KMS key id.
    pub fn GetKeyID(&self) -> String {
        match self {
            ServerSide::Kms { keyID, .. } => keyID.clone(),
            _ => String::new(),
        }
    }

    // Marshal adds encryption headers to the provided HTTP headers. It marshals encryption headers
    // for SSE-C copy-source variants using the copy-source header names.
    pub fn Marshal(&self, h: &mut HashMap<String, String>) {
        match self {
            ServerSide::S3 => {
                h.insert(SseGenericHeader.to_string(), "AES256".to_string());
            }
            ServerSide::Kms { keyID, context } => {
                h.insert(SseGenericHeader.to_string(), "aws:kms".to_string());
                if keyID != "" {
                    h.insert(SseKmsKeyID.to_string(), keyID.clone());
                }
                if let Some(ctx) = context {
                    h.insert(SseEncryptionContext.to_string(), ctx.clone());
                }
            }
            ServerSide::C { key } => {
                let sum = md5_sum(key);
                h.insert(SseCustomerAlgorithm.to_string(), "AES256".to_string());
                h.insert(SseCustomerKey.to_string(), base64::engine::general_purpose::STANDARD.encode(key));
                h.insert(SseCustomerKeyMD5.to_string(), base64::engine::general_purpose::STANDARD.encode(sum));
            }
            ServerSide::CCopy { key } => {
                let sum = md5_sum(key);
                h.insert(SseCopyCustomerAlgorithm.to_string(), "AES256".to_string());
                h.insert(SseCopyCustomerKey.to_string(), base64::engine::general_purpose::STANDARD.encode(key));
                h.insert(SseCopyCustomerKeyMD5.to_string(), base64::engine::general_purpose::STANDARD.encode(sum));
            }
        }
    }

    // MarshalHeader is Marshal into any header-like container exposing Set(k, v).
    pub fn MarshalTo<F: FnMut(&str, &str)>(&self, mut set: F) {
        let mut m = HashMap::new();
        self.Marshal(&mut m);
        for (k, v) in m.iter() {
            set(k, v);
        }
    }
}

fn md5_sum(data: &[u8]) -> Vec<u8> {
    use md5::Digest;
    let mut h = md5::Md5::new();
    h.update(data);
    h.finalize().to_vec()
}

// NewSSE returns a server-side-encryption using S3 managed keys.
pub fn NewSSE() -> ServerSide {
    ServerSide::S3
}

// KMS context accepted by NewSSEKMS (Go: interface{} marshalled to JSON).
pub trait KMSContext {
    fn into_context(self) -> Option<HashMap<String, String>>;
}
impl KMSContext for Option<HashMap<String, String>> {
    fn into_context(self) -> Option<HashMap<String, String>> {
        self
    }
}
impl KMSContext for HashMap<String, String> {
    fn into_context(self) -> Option<HashMap<String, String>> {
        Some(self)
    }
}
impl KMSContext for &HashMap<String, String> {
    fn into_context(self) -> Option<HashMap<String, String>> {
        Some(self.clone())
    }
}

// NewSSEKMS returns a new server-side-encryption using SSE-KMS and the provided Key Id and context.
pub fn NewSSEKMS<C: KMSContext>(keyID: &str, context: C) -> Result<ServerSide> {
    let ctx = match context.into_context() {
        None => None,
        Some(m) => {
            // Go marshals a map with sorted keys.
            let sorted: std::collections::BTreeMap<String, String> = m.into_iter().collect();
            let b = serde_json::to_vec(&sorted)?;
            Some(base64::engine::general_purpose::STANDARD.encode(b))
        }
    };
    Ok(ServerSide::Kms { keyID: keyID.to_string(), context: ctx })
}

// NewSSEC returns a new server-side-encryption using SSE-C and the provided key.
// The key must be 32 bytes long.
pub fn NewSSEC(key: &[u8]) -> Result<ServerSide> {
    if key.len() != 32 {
        return Err(anyhow!("encrypt: SSE-C key must be 256 bit long"));
    }
    Ok(ServerSide::C { key: key.to_vec() })
}

// SSECopy transforms a SSE-C encryption into a SSE-C copy encryption. This is required for SSE-C key
// rotation or a SSE-C copy where the source and the destination should be encrypted.
pub fn SSECopy(sse: ServerSide) -> ServerSide {
    match sse {
        ServerSide::C { key } => ServerSide::CCopy { key },
        other => other,
    }
}

// SSE transforms a SSE-C copy encryption into a SSE-C encryption. It is the inverse of SSECopy(...).
// If the provided sse is no SSE-C copy encryption, SSE returns sse unmodified.
pub fn SSE(sse: Option<ServerSide>) -> Option<ServerSide> {
    match sse {
        Some(ServerSide::CCopy { key }) => Some(ServerSide::C { key }),
        other => other,
    }
}

// DefaultPbkdf2Iterations is the PBKDF2 iteration count used by the client-side cbc helpers.
pub const DefaultPbkdf2Iterations: u32 = 4096;
