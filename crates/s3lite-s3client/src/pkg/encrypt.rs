//! s3client/pkg/encrypt -- server side encryption descriptors.
//!
//! Go models `ServerSide` as an interface; call sites compare (`!=`), clone and store it in
//! `Option<ServerSide>`, so it is a closed enum here.
#![warn(unused_must_use)]
use crate::prelude::*;

pub const SSE_GENERIC_HEADER: &str = "X-Amz-Server-Side-Encryption";
pub const SSE_KMS_KEY_ID: &str = "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id";
pub const SSE_ENCRYPTION_CONTEXT: &str = "X-Amz-Server-Side-Encryption-Context";
pub const SSE_CUSTOMER_ALGORITHM: &str = "X-Amz-Server-Side-Encryption-Customer-Algorithm";
pub const SSE_CUSTOMER_KEY: &str = "X-Amz-Server-Side-Encryption-Customer-Key";
pub const SSE_CUSTOMER_KEY_MD5: &str = "X-Amz-Server-Side-Encryption-Customer-Key-Md5";
pub const SSE_COPY_CUSTOMER_ALGORITHM: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Algorithm";
pub const SSE_COPY_CUSTOMER_KEY: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key";
pub const SSE_COPY_CUSTOMER_KEY_MD5: &str = "X-Amz-Copy-Source-Server-Side-Encryption-Customer-Key-Md5";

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
    pub fn string(&self) -> &'static str {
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
    Kms { key_id: String, context: Option<String> },
    // SSE-C: customer provided 256 bit key.
    Customer { key: Vec<u8> },
    // SSE-C used as the *source* of a copy operation.
    CustomerCopy { key: Vec<u8> },
}

impl ServerSide {
    // Type returns the server-side-encryption method.
    pub fn type_(&self) -> Type {
        match self {
            ServerSide::S3 => Type::S3,
            ServerSide::Kms { .. } => Type::KMS,
            ServerSide::Customer { .. } | ServerSide::CustomerCopy { .. } => Type::SSEC,
        }
    }

    // GetKeyID returns the KMS key id.
    pub fn get_key_id(&self) -> String {
        match self {
            ServerSide::Kms { key_id, .. } => key_id.clone(),
            _ => String::new(),
        }
    }

    // Marshal adds encryption headers to the provided HTTP headers. It marshals encryption headers
    // for SSE-C copy-source variants using the copy-source header names.
    pub fn marshal(&self, headers: &mut HashMap<String, String>) {
        match self {
            ServerSide::S3 => {
                headers.insert(SSE_GENERIC_HEADER.to_string(), "AES256".to_string());
            }
            ServerSide::Kms { key_id, context } => {
                headers.insert(SSE_GENERIC_HEADER.to_string(), "aws:kms".to_string());
                if key_id != "" {
                    headers.insert(SSE_KMS_KEY_ID.to_string(), key_id.clone());
                }
                if let Some(ctx) = context {
                    headers.insert(SSE_ENCRYPTION_CONTEXT.to_string(), ctx.clone());
                }
            }
            ServerSide::Customer { key } => {
                let sum = md5_sum(key);
                headers.insert(SSE_CUSTOMER_ALGORITHM.to_string(), "AES256".to_string());
                headers.insert(SSE_CUSTOMER_KEY.to_string(), base64::engine::general_purpose::STANDARD.encode(key));
                headers.insert(SSE_CUSTOMER_KEY_MD5.to_string(), base64::engine::general_purpose::STANDARD.encode(sum));
            }
            ServerSide::CustomerCopy { key } => {
                let sum = md5_sum(key);
                headers.insert(SSE_COPY_CUSTOMER_ALGORITHM.to_string(), "AES256".to_string());
                headers.insert(SSE_COPY_CUSTOMER_KEY.to_string(), base64::engine::general_purpose::STANDARD.encode(key));
                headers.insert(SSE_COPY_CUSTOMER_KEY_MD5.to_string(), base64::engine::general_purpose::STANDARD.encode(sum));
            }
        }
    }

    // MarshalHeader is Marshal into any header-like container exposing Set(k, v).
    pub fn marshal_to<F: FnMut(&str, &str)>(&self, mut set: F) {
        let mut headers = HashMap::new();
        self.marshal(&mut headers);
        for (k, value) in headers.iter() {
            set(k, value);
        }
    }
}

fn md5_sum(data: &[u8]) -> Vec<u8> {
    use md5::Digest;
    let mut hasher = md5::Md5::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

// NewSSE returns a server-side-encryption using S3 managed keys.
pub fn new_sse() -> ServerSide {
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
pub fn new_ssekms<C: KMSContext>(key_id: &str, context: C) -> Result<ServerSide> {
    let ctx = match context.into_context() {
        None => None,
        Some(context) => {
            // Go marshals a map with sorted keys.
            let sorted: std::collections::BTreeMap<String, String> = context.into_iter().collect();
            let bytes = serde_json::to_vec(&sorted)?;
            Some(base64::engine::general_purpose::STANDARD.encode(bytes))
        }
    };
    Ok(ServerSide::Kms { key_id: key_id.to_string(), context: ctx })
}

// NewSSEC returns a new server-side-encryption using SSE-C and the provided key.
// The key must be 32 bytes long.
pub fn new_ssec(key: &[u8]) -> Result<ServerSide> {
    if key.len() != 32 {
        return Err(anyhow!("encrypt: SSE-C key must be 256 bit long"));
    }
    Ok(ServerSide::Customer { key: key.to_vec() })
}

// SSECopy transforms a SSE-C encryption into a SSE-C copy encryption. This is required for SSE-C key
// rotation or a SSE-C copy where the source and the destination should be encrypted.
pub fn sse_copy(sse: ServerSide) -> ServerSide {
    match sse {
        ServerSide::Customer { key } => ServerSide::CustomerCopy { key },
        other => other,
    }
}

// SSE transforms a SSE-C copy encryption into a SSE-C encryption. It is the inverse of SSECopy(...).
// If the provided sse is no SSE-C copy encryption, SSE returns sse unmodified.
pub fn sse(sse: Option<ServerSide>) -> Option<ServerSide> {
    match sse {
        Some(ServerSide::CustomerCopy { key }) => Some(ServerSide::Customer { key }),
        other => other,
    }
}

// DefaultPbkdf2Iterations is the PBKDF2 iteration count used by the client-side cbc helpers.
pub const DEFAULT_PBKDF2_ITERATIONS: u32 = 4096;
