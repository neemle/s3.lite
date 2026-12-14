//! What a stored version says about how its bytes were transformed: encryption, compression and tiering.

use std::collections::BTreeMap;
use std::fmt;

/// The entries of a key management context, ordered by the bytes of their names.
pub type KmsContext = BTreeMap<String, String>;

/// Key bytes. Its text form never shows them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SecretKey(pub [u8; 32]);

impl fmt::Debug for SecretKey {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("SecretKey(..)")
    }
}

/// Who holds the key that protects an encrypted object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseKind {
    /// The client sends the key with every request.
    Customer,
    /// The server's default key of the key management service.
    Managed,
    /// A named key of the key management service.
    Kms,
}

/// How the sealing key of an object is derived.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealAlgorithm {
    DareHmacSha256,
    /// Read only.
    LegacyDareSha256,
}

/// The object key as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedKey {
    pub algorithm: SealAlgorithm,
    pub iv: [u8; 32],
    pub sealed: [u8; 64],
}

/// The data key of the key management service, as the version remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KmsDataKey {
    pub key_id: String,
    pub ciphertext: Vec<u8>,
}

/// The encryption entries of one version or unfinished upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionRecord {
    pub kind: SseKind,
    pub key: SealedKey,
    pub data_key: Option<KmsDataKey>,
    /// The context the client gave, without the entry the server adds.
    pub context: Option<KmsContext>,
    /// Written by multipart upload: every part has its own key.
    pub multipart: bool,
}

/// The bucket and object name a sealed key is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectAddress<'name> {
    pub bucket: &'name str,
    pub object: &'name str,
}

/// What an object key is sealed with.
#[derive(Debug, Clone, Copy)]
pub struct KeyBinding<'name> {
    pub kind: SseKind,
    /// The client's key, or the plaintext of the data key.
    pub external: &'name SecretKey,
    pub address: ObjectAddress<'name>,
}

/// A value kept encrypted under a key derived from the object key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SealedField {
    ETag,
    Checksum,
    CompressionIndex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    S2,
    /// Read only: a framed Snappy stream, decoded as S2 is.
    Snappy,
}

/// One part of a compressed object, as a ranged read needs it.
#[derive(Debug, Clone, Copy)]
pub struct CompressedPart<'index> {
    pub stored_size: u64,
    pub actual_size: u64,
    /// The index as the part record holds it, opened when the object is encrypted.
    pub index: Option<&'index [u8]>,
}

/// Where a ranged read starts in the stored stream and what it drops on the way to the wanted bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadPlan {
    pub first_part: usize,
    pub stored_offset: u64,
    pub stored_length: u64,
    /// The package number decryption starts with.
    pub sequence: u32,
    /// Bytes to drop after decryption.
    pub skip_stream: u64,
    /// Bytes to drop after decompression.
    pub skip_content: u64,
}

/// A version whose data lives on a tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    pub object: String,
    /// Empty when the tier gave no version id.
    pub remote_version: String,
    pub tier: String,
}

/// The state of a copy brought back from a tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreState {
    Ongoing,
    Restored { expires_unix: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformError {
    /// Stored metadata that cannot be what a writer wrote.
    Damaged(&'static str),
    /// A stored algorithm or scheme that is not known.
    Unsupported(&'static str),
    /// A sealed value that the key does not open.
    NotAuthentic,
    /// A request that no stored form stands for.
    Invalid(&'static str),
    OutOfRange,
}

impl fmt::Display for TransformError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Damaged(what) => write!(out, "damaged transformation metadata: {what}"),
            Self::Unsupported(what) => write!(out, "unsupported transformation: {what}"),
            Self::NotAuthentic => out.write_str("sealed value is not authentic"),
            Self::Invalid(what) => write!(out, "invalid transformation request: {what}"),
            Self::OutOfRange => out.write_str("range outside the object"),
        }
    }
}

impl std::error::Error for TransformError {}
