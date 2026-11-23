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

// InvalidRange - invalid range typed error.
#[derive(Debug, Clone, Default)]
pub struct InvalidRange {
    pub offset_begin: i64,
    pub offset_end: i64,
    pub resource_size: i64,
}

impl InvalidRange {
pub fn error(&self) -> String {
        let invalid_range = self;
        format!("The requested range 'bytes={}-{}' is not satisfiable", invalid_range.offset_begin, invalid_range.offset_end)
    }
}

impl std::fmt::Display for InvalidRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidRange {}
