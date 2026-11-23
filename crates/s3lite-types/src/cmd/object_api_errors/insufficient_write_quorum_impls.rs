use super::InsufficientWriteQuorum;
use crate::cmd::object_api_datatypes::ObjectInfo;
use crate::cmd::storage_errors::StorageError;
use crate::domain::types::erasure_errors::ErasureError;
use crate::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Error;
use s3lite_kernel::domain::kernel::miscutil::unwrap_all;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, decode_dir_object};
use serde::{Deserialize, Serialize};
use s3lite_errkit::Shared;
use crate::reloc::erasure::DataMovementError;
use crate::cmd::object_api_errors::object_err::anyhow_source;

// TODO(port): Go's InsufficientWriteQuorum.Unwrap() returns ErasureError::WriteQuorum (not GenericError.Err);
// the source is GenericError.Err, errors::Is must special-case it.
impl std::error::Error for InsufficientWriteQuorum {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.err.as_deref().map(anyhow_source)
    }
}
