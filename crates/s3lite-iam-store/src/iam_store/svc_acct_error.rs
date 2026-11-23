
// Service account failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum SvcAcctError {
    #[error("invalid service account expiration")]
    InvalidExpiration,
}
