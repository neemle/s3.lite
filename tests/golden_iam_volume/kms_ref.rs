
/// An optional KMS used to decrypt the IAM and config files of an encrypted volume.
pub(super) type KmsRef<'a> = Option<&'a s3lite_api::internal::kms::KMS>;
