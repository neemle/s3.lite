
// EncryptionError - server-side encryption request and key failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum EncryptionError {
    /// AWS errors for invalid SSE-C requests.
    #[error("The object was stored using a form of SSE")]
    EncryptedObject,
    /// R8 (W3): the ErrObjectTampered text in s3lite-types needs it
    /// error returned when invalid encryption parameters are specified
    #[error("The encryption parameters are not applicable to this object")]
    InvalidEncryptionParameters,
    #[error("SSE-C encryption parameters are not supported on this bucket")]
    InvalidEncryptionParametersSSEC,
    #[error("The SSE-C key for key-rotation is not correct")]
    InvalidSSEParameters,
    #[error("A default encryption already exists on KMS")]
    KMSDefaultKeyAlreadyConfigured,
    #[error("Unknown KMS key ID")]
    KMSKeyNotFound,
    #[error("KMS not configured for a server side encrypted objects")]
    KMSNotConfigured,
}
