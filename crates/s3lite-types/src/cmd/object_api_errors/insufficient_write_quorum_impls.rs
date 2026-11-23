use super::InsufficientWriteQuorum;
use crate::cmd::object_api_errors::object_err::anyhow_source;

// TODO(port): Go's InsufficientWriteQuorum.Unwrap() returns ErasureError::WriteQuorum (not GenericError.Err);
// the source is GenericError.Err, errors::Is must special-case it.
impl std::error::Error for InsufficientWriteQuorum {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.err.as_deref().map(anyhow_source)
    }
}
