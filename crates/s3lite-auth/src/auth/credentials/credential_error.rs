
// Credential validation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum CredentialError {
    /// Common errors generated for access and secret key validation.
    #[error("access key length should be between 3 and 20")]
    InvalidAccessKeyLength,
    #[error("secret key length should be between 8 and 40")]
    InvalidSecretKeyLength,
    #[error("access key must be specified if secret key is specified")]
    NoAccessKeyWithSecretKey,
    #[error("secret key must be specified if access key is specified")]
    NoSecretKeyWithAccessKey,
    #[error("access key contains one of reserved characters '=' or ','")]
    ContainsReservedChars,
    /// ErrInvalidDuration invalid token expiry
    #[error("invalid token expiry")]
    InvalidTokenExpiry,
}
