
// ErrInvalidChecksum is returned when an invalid checksum is provided in headers.
#[derive(Clone, Debug, PartialEq)]
pub struct InvalidChecksumError;

impl std::fmt::Display for InvalidChecksumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid checksum")
    }
}

impl std::error::Error for InvalidChecksumError {}
