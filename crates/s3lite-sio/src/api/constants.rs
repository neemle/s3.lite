use crate::api::Algorithm;

pub const AES_256_GCM: Algorithm = Algorithm::Aes256Gcm;

pub const CHA_CHA20_POLY1305: Algorithm = Algorithm::ChaCha20Poly1305;

/// DefaultBufSize is the default plaintext chunk size of a Stream.
pub const DEFAULT_BUF_SIZE: usize = 1 << 14;
