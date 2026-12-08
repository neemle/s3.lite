use super::InsufficientWriteQuorum;
use crate::cmd::object_api_errors::object_err::anyhow_source;

impl std::error::Error for InsufficientWriteQuorum {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.err.as_deref().map(anyhow_source)
    }
}
