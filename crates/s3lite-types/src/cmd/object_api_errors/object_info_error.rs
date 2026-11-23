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

// ObjectInfoError - Go object layers return `(ObjectInfo, error)`: the ObjectInfo of a delete marker (name, version id,
// replication state, mod time) travels together with StorageError::FileNotFound / RequestError::MethodNotAllowed. Rust results carry one
// value, so the info rides on the error instead: this wrapper is transparent (same message, `source()` is the original
// typed error, so errors::Is / errors::As and toAPIError see the inner error) and objectInfoOfErr() recovers the info.
#[derive(Debug, Clone)]
pub(crate) struct ObjectInfoError {
    pub info: Box<ObjectInfo>,
    pub err: Shared,
}

impl std::fmt::Display for ObjectInfoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.err)
    }
}

impl std::error::Error for ObjectInfoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(anyhow_source(&self.err))
    }
}
