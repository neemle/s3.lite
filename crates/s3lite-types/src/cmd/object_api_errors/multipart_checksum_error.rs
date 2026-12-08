
// MultipartChecksumError - complete-multipart checksum failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum MultipartChecksumError {
    #[error("complete multipart checksum mismatch")]
    CompleteMultipartChecksumMismatch,
    #[error("complete multipart checksum type mismatch")]
    CompleteMultipartChecksumTypeMismatch,
    #[error("missing multipart part checksum")]
    MissingPartChecksum,
}
