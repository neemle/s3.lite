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
