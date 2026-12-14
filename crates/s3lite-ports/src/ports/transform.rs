use s3lite_stored_model::{
    CompressedPart, Compression, EncryptionRecord, Entries, KeyBinding, KmsContext, ObjectAddress, ObjectVersion,
    ReadPlan, RestoreState, SealedField, SealedKey, SecretKey, SseKind, StoredNames, TransformError, Transition,
};
use std::ops::Range;

/// How internal metadata keys are told apart and spelled; the drive layout knows.
pub trait InternalKeys: Send + Sync {
    /// The rest of a metadata key that counts as internal under this naming; `None` for any other key.
    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str>;

    fn names(&self) -> &StoredNames;
}

/// Server-side encryption as a version records it.
pub trait EncryptionFormat: Send + Sync {
    /// `None` for a version that is not encrypted.
    fn read_encryption(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<EncryptionRecord>, TransformError>;

    fn encryption_entries(&self, record: &EncryptionRecord) -> Result<Entries, TransformError>;

    fn derive_object_key(&self, external: &SecretKey, random: &[u8; 32]) -> SecretKey;

    fn seal_object_key(
        &self,
        binding: &KeyBinding<'_>,
        object_key: &SecretKey,
        iv: [u8; 32],
    ) -> Result<SealedKey, TransformError>;

    fn open_object_key(&self, binding: &KeyBinding<'_>, sealed: &SealedKey) -> Result<SecretKey, TransformError>;

    fn part_key(&self, object_key: &SecretKey, part_number: u32) -> SecretKey;

    /// An empty value stays empty.
    fn seal_value(&self, object_key: &SecretKey, field: SealedField, value: &[u8]) -> Result<Vec<u8>, TransformError>;

    fn open_value(&self, object_key: &SecretKey, field: SealedField, sealed: &[u8]) -> Result<Vec<u8>, TransformError>;

    /// The `etag` entry of an encrypted version or part whose source value is `source`.
    fn stored_etag(&self, object_key: &SecretKey, source: &[u8]) -> Result<String, TransformError>;

    /// The ETag a client is shown for a stored one; a managed key object needs its object key.
    fn client_etag(
        &self,
        kind: SseKind,
        object_key: Option<&SecretKey>,
        stored: &str,
    ) -> Result<String, TransformError>;

    /// The ETag of a multipart object from the part ETags as the client sent them.
    fn multipart_etag(&self, part_etags: &[&str]) -> String;

    /// The context the key management service is asked with; `None` where it is not asked.
    fn kms_context(&self, kind: SseKind, client: &KmsContext, address: ObjectAddress<'_>) -> Option<KmsContext>;

    /// The exact bytes of a context.
    fn context_bytes(&self, context: &KmsContext) -> Vec<u8>;

    fn encrypted_size(&self, plain_size: u64) -> Result<u64, TransformError>;

    fn decrypted_size(&self, stored_size: u64) -> Result<u64, TransformError>;

    /// Whether an encrypted version is read part by part with part keys.
    fn is_multipart(&self, record: &EncryptionRecord, version: &ObjectVersion) -> bool;

    /// The read of the client bytes `wanted` of an encrypted, not compressed object with parts of these stored sizes.
    fn plan_encrypted_read(&self, stored_sizes: &[u64], wanted: Range<u64>) -> Result<ReadPlan, TransformError>;
}

/// Compression as a version records it.
pub trait CompressionFormat: Send + Sync {
    /// `None` for a version that is not compressed.
    fn read_compression(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Compression>, TransformError>;

    /// The entry a writer of compressed data adds.
    fn compression_entry(&self) -> (Vec<u8>, Vec<u8>);

    fn actual_size_entry(&self, size: u64) -> (Vec<u8>, Vec<u8>);

    /// The size of the client's bytes of a version. A recorded size is returned as it is, a negative one included.
    fn actual_size(&self, version: &ObjectVersion) -> Result<i64, TransformError>;

    /// The index a part record keeps, from the index chunk the stream writer made; `None` where none is kept.
    fn stored_index(&self, actual_size: u64, index_chunk: &[u8]) -> Option<Vec<u8>>;

    /// The read from the client byte `offset` to the end of a compressed object.
    fn plan_compressed_read(
        &self,
        parts: &[CompressedPart<'_>],
        encrypted: bool,
        offset: u64,
    ) -> Result<ReadPlan, TransformError>;
}

/// Data moved to a tier.
pub trait TierFormat: Send + Sync {
    /// `None` for a version whose data was not moved.
    fn read_transition(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Transition>, TransformError>;

    fn transition_entries(&self, transition: &Transition) -> Entries;

    /// The name of a new remote object, without the tier's prefix; `id` is a fresh random UUID.
    fn remote_object_name(&self, deployment: &str, bucket: &str, id: [u8; 16]) -> String;

    fn remote_key(&self, tier_prefix: &str, name: &str) -> String;

    /// The restore entry of a version; `None` for a value that states no restore.
    fn read_restore(&self, value: &str) -> Option<RestoreState>;

    fn restore_value(&self, state: RestoreState) -> Result<String, TransformError>;
}

/// The transformations of stored data of one format.
pub trait ObjectTransform: EncryptionFormat + CompressionFormat + TierFormat {}
