
// IamRevisionError - outcomes of a revision-checked IAM write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum IamRevisionError {
    #[error("IAM update predates a stored revision or revocation")]
    StaleUpdate,
    #[error("IAM identity is absent or deleted in storage")]
    IdentityGone,
    #[error("IAM identity edit changes nothing")]
    IdentityUnchanged,
    /// The parent is still live; callers must not broadcast a user deletion when
    /// only its revocation boundary was retained.
    #[error("IAM revocation recorded without deleting the record")]
    RevocationRetained,
}
