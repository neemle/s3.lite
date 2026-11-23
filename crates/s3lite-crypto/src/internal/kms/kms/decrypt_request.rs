use crate::internal::kms::context::Context;

// DecryptRequest is a structure containing fields
// and options for decrypting data.
#[derive(Debug, Clone, Default)]
pub struct DecryptRequest {
    // Name is the name of the master key used decrypt
    // the ciphertext.
    pub name: String,

    // Version is the version of the master used for
    // decryption. If empty, the latest key version
    // is used.
    pub version: i64,

    // Ciphertext is the encrypted data that gets
    // decrypted.
    pub ciphertext: Vec<u8>,

    // AssociatedData is the crypto. associated data.
    // It must match the data used during encryption
    // or data key generation.
    pub associated_data: Context,
}
