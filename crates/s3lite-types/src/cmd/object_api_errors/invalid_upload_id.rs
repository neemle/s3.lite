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

// InvalidUploadID invalid upload id.
#[derive(Debug, Clone, Default)]
pub struct InvalidUploadID {
    pub bucket: String,
    pub object: String,
    pub upload_id: String,
}

impl InvalidUploadID {
pub fn error(&self) -> String {
        let invalid_upload_id = self;
        "Invalid upload id ".to_string() + &invalid_upload_id.upload_id
    }
}

impl std::fmt::Display for InvalidUploadID {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidUploadID {}
