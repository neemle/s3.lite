//! The transformations of stored data as the current on-disk format records them. Not implemented yet.

use s3lite_ports::ports::transform::{
    CompressionFormat, EncryptionFormat, InternalKeys, ObjectTransform, TierFormat,
};
use s3lite_stored_model::{
    CompressedPart, Compression, EncryptionRecord, Entries, KeyBinding, KmsContext, ObjectAddress, ObjectVersion,
    ReadPlan, RestoreState, SealedField, SealedKey, SecretKey, SseKind, TransformError, Transition,
};
use std::ops::Range;
use std::sync::Arc;

const MISSING: TransformError = TransformError::Unsupported("not implemented");
const NO_PLAN: ReadPlan = ReadPlan {
    first_part: 0,
    stored_offset: 0,
    stored_length: 0,
    sequence: 0,
    skip_stream: 0,
    skip_content: 0,
};

pub struct V1Transform {
    keys: Arc<dyn InternalKeys>,
}

impl V1Transform {
    #[must_use]
    pub fn new(keys: Arc<dyn InternalKeys>) -> Self {
        Self { keys }
    }
}

impl EncryptionFormat for V1Transform {
    fn read_encryption(&self, _: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<EncryptionRecord>, TransformError> {
        Err(MISSING)
    }

    fn encryption_entries(&self, _: &EncryptionRecord) -> Result<Entries, TransformError> {
        Err(MISSING)
    }

    fn derive_object_key(&self, _: &SecretKey, _: &[u8; 32]) -> SecretKey {
        SecretKey([0; 32])
    }

    fn seal_object_key(&self, _: &KeyBinding<'_>, _: &SecretKey, _: [u8; 32]) -> Result<SealedKey, TransformError> {
        Err(MISSING)
    }

    fn open_object_key(&self, _: &KeyBinding<'_>, _: &SealedKey) -> Result<SecretKey, TransformError> {
        Err(MISSING)
    }

    fn part_key(&self, _: &SecretKey, _: u32) -> SecretKey {
        SecretKey([0; 32])
    }

    fn seal_value(&self, _: &SecretKey, _: SealedField, _: &[u8]) -> Result<Vec<u8>, TransformError> {
        Err(MISSING)
    }

    fn open_value(&self, _: &SecretKey, _: SealedField, _: &[u8]) -> Result<Vec<u8>, TransformError> {
        Err(MISSING)
    }

    fn stored_etag(&self, _: &SecretKey, _: &[u8]) -> Result<String, TransformError> {
        Err(MISSING)
    }

    fn client_etag(&self, _: SseKind, _: Option<&SecretKey>, _: &str) -> Result<String, TransformError> {
        Err(MISSING)
    }

    fn multipart_etag(&self, _: &[&str]) -> String {
        String::new()
    }

    fn kms_context(&self, _: SseKind, _: &KmsContext, _: ObjectAddress<'_>) -> Option<KmsContext> {
        None
    }

    fn context_bytes(&self, _: &KmsContext) -> Vec<u8> {
        Vec::new()
    }

    fn encrypted_size(&self, _: u64) -> Result<u64, TransformError> {
        Err(MISSING)
    }

    fn decrypted_size(&self, _: u64) -> Result<u64, TransformError> {
        Err(MISSING)
    }

    fn is_multipart(&self, _: &EncryptionRecord, _: &ObjectVersion) -> bool {
        false
    }

    fn plan_encrypted_read(&self, _: &[u64], _: Range<u64>) -> Result<ReadPlan, TransformError> {
        Ok(NO_PLAN)
    }
}

impl CompressionFormat for V1Transform {
    fn read_compression(&self, _: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Compression>, TransformError> {
        Err(MISSING)
    }

    fn compression_entry(&self) -> (Vec<u8>, Vec<u8>) {
        (self.keys.names().internal_prefix_capitalised.clone().into_bytes(), Vec::new())
    }

    fn actual_size_entry(&self, _: u64) -> (Vec<u8>, Vec<u8>) {
        (Vec::new(), Vec::new())
    }

    fn actual_size(&self, _: &ObjectVersion) -> Result<u64, TransformError> {
        Err(MISSING)
    }

    fn stored_index(&self, _: u64, _: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn plan_compressed_read(&self, _: &[CompressedPart<'_>], _: bool, _: u64) -> Result<ReadPlan, TransformError> {
        Err(MISSING)
    }
}

impl TierFormat for V1Transform {
    fn read_transition(&self, _: &[(Vec<u8>, Vec<u8>)]) -> Result<Option<Transition>, TransformError> {
        Err(MISSING)
    }

    fn transition_entries(&self, _: &Transition) -> Entries {
        Entries::new()
    }

    fn remote_object_name(&self, _: &str, _: &str, _: [u8; 16]) -> String {
        String::new()
    }

    fn remote_key(&self, _: &str, _: &str) -> String {
        String::new()
    }

    fn read_restore(&self, _: &str) -> Option<RestoreState> {
        None
    }

    fn restore_value(&self, _: RestoreState) -> Result<String, TransformError> {
        Err(MISSING)
    }
}

impl ObjectTransform for V1Transform {}

#[cfg(test)]
mod tests;
