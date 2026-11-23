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

// InvalidPart One or more of the specified parts could not be found
#[derive(Debug, Clone, Default)]
pub struct InvalidPart {
    pub part_number: i32,
    pub exp_e_tag: String,
    pub got_e_tag: String,
}

impl InvalidPart {
pub fn error(&self) -> String {
        let invalid_part = self;
        format!("Specified part could not be found. PartNumber {}, Expected {}, got {}", invalid_part.part_number, invalid_part.exp_e_tag, invalid_part.got_e_tag)
    }
}

impl std::fmt::Display for InvalidPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidPart {}
