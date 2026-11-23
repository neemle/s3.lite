use crate::internal::{crypto, kms};

/// How a rotation encrypts an object again.
pub struct NewEncryption {
    pub(super) kms_target: bool,
    pub(super) key_id: String,
    pub context: kms::Context,
    pub(super) replace_context: bool,
}

impl NewEncryption {
pub(super) fn kind(&self) -> &'static dyn crypto::Type {
        if self.kms_target { &crypto::S3KMS } else { &crypto::S3 }
    }
}
