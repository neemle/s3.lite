
// MultipartChecksumError - complete-multipart checksum failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MultipartChecksumError {
    /// TODO(port): Go uses errors.New + %w wrapping; here the sentinels are plain anyhow
    /// errors and the wrapped errors below carry "sentinel: description" as message.
    #[error("complete multipart checksum mismatch")]
    CompleteMultipartChecksumMismatch,
    #[error("complete multipart checksum type mismatch")]
    CompleteMultipartChecksumTypeMismatch,
    #[error("missing multipart part checksum")]
    MissingPartChecksum,
}
