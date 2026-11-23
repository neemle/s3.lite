
/// The key that decrypts the ETags of the parts of an encrypted upload.
pub struct UploadEncryption {
    pub(super) object_key: Vec<u8>,
    pub(super) is_sse_s3: bool,
}
