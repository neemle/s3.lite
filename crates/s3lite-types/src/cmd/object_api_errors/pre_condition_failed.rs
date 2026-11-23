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

// PreConditionFailed - Check if copy precondition failed
#[derive(Debug, Clone, Default)]
pub struct PreConditionFailed {}

impl PreConditionFailed {
pub fn error(&self) -> String {
        "At least one of the pre-conditions you specified did not hold".to_string()
    }
}

impl std::fmt::Display for PreConditionFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for PreConditionFailed {}
