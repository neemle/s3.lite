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
use crate::cmd::object_api_errors::rq_err_type::RQErrType;

// InsufficientReadQuorum storage cannot satisfy quorum for read operation.
#[derive(Debug, Default, Clone)]
pub struct InsufficientReadQuorum {
    pub bucket: String,
    pub object: String,
    pub err: Option<s3lite_errkit::Shared>,
    pub type_: RQErrType,
}

impl InsufficientReadQuorum {
pub fn error(&self) -> String {
        let insufficient_read_quorum = self;
        "Storage resources are insufficient for the read operation ".to_string() + &insufficient_read_quorum.bucket + "/" + &insufficient_read_quorum.object
    }

// Unwrap the error.
    pub fn unwrap(&self) -> &Error {
        ErasureError::ReadQuorum.shared()
    }
}

impl std::fmt::Display for InsufficientReadQuorum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InsufficientReadQuorum {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(anyhow_source(self.unwrap()))
    }
}
