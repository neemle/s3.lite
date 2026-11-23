use s3lite_crypto::internal::kms;

/// The keys an object is rotated from and to, and the KMS context of the new key.
pub struct RotateKeyRequest<'a> {
    pub old_key: &'a [u8],
    pub new_key_id: &'a str,
    pub new_key: &'a [u8],
    pub bucket: &'a str,
    pub object: &'a str,
    pub crypto_ctx: kms::Context,
}
