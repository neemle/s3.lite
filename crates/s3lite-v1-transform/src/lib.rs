//! Encryption, compression and tiering of stored data as the current on-disk format records them: the metadata
//! entries, the sealed keys and values, the size and range arithmetic. Written from the specification nodes of
//! section 3; the data streams themselves are made by the leaf libraries.

mod compression;
mod context;
mod encryption;
mod entries;
mod etags;
mod keys;
mod ranges;
mod restore;
mod tiering;

use crate::entries::{Internal, entry};
use s3lite_ports::ports::transform::{CompressionFormat, EncryptionFormat, InternalKeys, ObjectTransform, TierFormat};
use s3lite_stored_model::{
    CompressedPart, Compression, EncryptionRecord, Entries, KeyBinding, KmsContext, ObjectAddress, ObjectVersion,
    ReadPlan, RestoreState, SealedField, SealedKey, SecretKey, SseKind, TransformError, Transition,
};
use std::ops::Range;
use std::sync::Arc;

/// The transformations of the current format under one naming.
pub struct V1Transform {
    keys: Arc<dyn InternalKeys>,
}

impl V1Transform {
    #[must_use]
    pub fn new(keys: Arc<dyn InternalKeys>) -> Self {
        Self { keys }
    }

    /// The ETag a client of a managed-key object is shown, for the object key that opens it. Unlike `client_etag` it has
    /// no case without a key, so it has no error.
    #[must_use]
    pub fn managed_etag(&self, object_key: &SecretKey, stored: &str) -> String {
        etags::managed(object_key, stored)
    }

    /// The entries of encryption and compression, which carry the capitalised prefix.
    fn capitalised<'call>(&'call self, system: &'call [(Vec<u8>, Vec<u8>)]) -> Internal<'call> {
        Internal {
            keys: self.keys.as_ref(),
            system,
            capitalised: true,
        }
    }
}

impl EncryptionFormat for V1Transform {
    fn read_encryption(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<EncryptionRecord>, TransformError> {
        encryption::read(&self.capitalised(system))
    }

    fn encryption_entries(&self, record: &EncryptionRecord) -> Result<Entries, TransformError> {
        encryption::write(&self.keys.names().internal_prefix_capitalised, record)
    }

    fn derive_object_key(&self, external: &SecretKey, random: &[u8; 32]) -> SecretKey {
        keys::object_key(external, random)
    }

    fn seal_object_key(
        &self,
        binding: &KeyBinding<'_>,
        object_key: &SecretKey,
        iv: [u8; 32],
    ) -> Result<SealedKey, TransformError> {
        Ok(keys::seal_object_key(binding, object_key, iv))
    }

    fn open_object_key(&self, binding: &KeyBinding<'_>, sealed: &SealedKey) -> Result<SecretKey, TransformError> {
        keys::open_object_key(binding, sealed)
    }

    fn part_key(&self, object_key: &SecretKey, part_number: u32) -> SecretKey {
        keys::part_key(object_key, part_number)
    }

    fn seal_value(&self, object_key: &SecretKey, field: SealedField, value: &[u8]) -> Result<Vec<u8>, TransformError> {
        Ok(keys::seal_value(object_key, field, value))
    }

    fn open_value(&self, object_key: &SecretKey, field: SealedField, sealed: &[u8]) -> Result<Vec<u8>, TransformError> {
        keys::open_value(object_key, field, sealed)
    }

    fn stored_etag(&self, object_key: &SecretKey, source: &[u8]) -> Result<String, TransformError> {
        Ok(etags::stored(object_key, source))
    }

    fn client_etag(
        &self,
        kind: SseKind,
        object_key: Option<&SecretKey>,
        stored: &str,
    ) -> Result<String, TransformError> {
        etags::shown(kind, object_key, stored)
    }

    fn multipart_etag(&self, part_etags: &[&str]) -> String {
        etags::multipart(part_etags)
    }

    fn kms_context(&self, kind: SseKind, client: &KmsContext, address: ObjectAddress<'_>) -> Option<KmsContext> {
        context::asked(kind, client, address)
    }

    fn context_bytes(&self, context: &KmsContext) -> Vec<u8> {
        context::bytes(context)
    }

    fn encrypted_size(&self, plain_size: u64) -> Result<u64, TransformError> {
        ranges::encrypted_size(plain_size)
    }

    fn decrypted_size(&self, stored_size: u64) -> Result<u64, TransformError> {
        ranges::decrypted_size(stored_size)
    }

    fn is_multipart(&self, record: &EncryptionRecord, version: &ObjectVersion) -> bool {
        ranges::is_multipart(record, version)
    }

    fn plan_encrypted_read(&self, stored_sizes: &[u64], wanted: Range<u64>) -> Result<ReadPlan, TransformError> {
        ranges::plan(stored_sizes, wanted)
    }
}

impl CompressionFormat for V1Transform {
    fn read_compression(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Compression>, TransformError> {
        compression::scheme(&self.capitalised(system))
    }

    fn compression_entry(&self) -> (Vec<u8>, Vec<u8>) {
        let prefix = &self.keys.names().internal_prefix_capitalised;
        entry(prefix, compression::SCHEME, compression::S2_SCHEME)
    }

    fn actual_size_entry(&self, size: u64) -> (Vec<u8>, Vec<u8>) {
        let prefix = &self.keys.names().internal_prefix_capitalised;
        entry(prefix, compression::ACTUAL_SIZE, &size.to_string())
    }

    fn actual_size(&self, version: &ObjectVersion) -> Result<i64, TransformError> {
        let system = version.system.as_deref().unwrap_or_default();
        let encrypted = || self.read_encryption(system).map(|record| record.is_some());
        compression::actual_size(&self.capitalised(system), version, encrypted)
    }

    fn stored_index(&self, actual_size: u64, index_chunk: &[u8]) -> Option<Vec<u8>> {
        compression::stored_index(actual_size, index_chunk)
    }

    fn plan_compressed_read(
        &self,
        parts: &[CompressedPart<'_>],
        encrypted: bool,
        offset: u64,
    ) -> Result<ReadPlan, TransformError> {
        compression::plan(parts, encrypted, offset)
    }
}

impl TierFormat for V1Transform {
    fn read_transition(&self, system: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Transition>, TransformError> {
        tiering::read(&Internal {
            keys: self.keys.as_ref(),
            system,
            capitalised: false,
        })
    }

    fn transition_entries(&self, transition: &Transition) -> Entries {
        tiering::write(&self.keys.names().internal_prefix, transition)
    }

    fn remote_object_name(&self, deployment: &str, bucket: &str, id: [u8; 16]) -> String {
        tiering::remote_object_name(deployment, bucket, id)
    }

    fn remote_key(&self, tier_prefix: &str, name: &str) -> String {
        tiering::remote_key(tier_prefix, name)
    }

    fn read_restore(&self, value: &str) -> Option<RestoreState> {
        restore::read(value)
    }

    fn restore_value(&self, state: RestoreState) -> Result<String, TransformError> {
        restore::write(state)
    }
}

impl ObjectTransform for V1Transform {}

#[cfg(test)]
mod tests;
