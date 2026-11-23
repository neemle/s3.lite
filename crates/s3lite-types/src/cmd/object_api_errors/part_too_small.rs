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

// PartTooSmall - error if part size is less than 5MB.
#[derive(Debug, Clone, Default)]
pub struct PartTooSmall {
    pub part_size: i64,
    pub part_number: i32,
    pub part_e_tag: String,
}

impl PartTooSmall {
pub fn error(&self) -> String {
        let part_too_small = self;
        format!("Part size for {} should be at least 5MB", part_too_small.part_number)
    }
}

impl std::fmt::Display for PartTooSmall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for PartTooSmall {}
