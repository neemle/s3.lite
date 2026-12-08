//! Golden tests for the encryption layers of .<vendor>.sys (DOS-83 volume switch):
//!   * the password protected payload reader DecryptData (argon2id|pbkdf2 + AES-256-GCM|ChaCha20-Poly1305 over sio STREAM),
//!     used for IAM files written under an older root secret;
//!   * config.EncryptBytes/DecryptBytes (builtin static-key KMS), used for IAM/config/history files when
//!     S3LITE_KMS_SECRET_KEY / KES is configured;
//!   * builtin KMS data keys, object key sealing, SSE-S3 metadata (internal/crypto).
//! Every ciphertext in tests/fixtures/reference_iam/crypto_vectors.json was produced by the reference code (crypto). The test
//! also writes what Rust produces into $GOLDEN_RUST_OUT/rust_out.json so the reference program can decrypt it (checkcrypto).

#[path = "../golden_common/compat.rs"]
mod compat;
mod b64;
mod vectors;
mod rust_out;
mod kms_reference;

