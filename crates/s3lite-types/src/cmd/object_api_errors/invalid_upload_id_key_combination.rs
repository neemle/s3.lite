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

// InvalidUploadIDKeyCombination - invalid upload id and key marker combination.
#[derive(Debug, Clone, Default)]
pub struct InvalidUploadIDKeyCombination {
    pub upload_id_marker: String,
    pub key_marker: String,
}

impl InvalidUploadIDKeyCombination {
pub fn error(&self) -> String {
        let invalid_upload_idkey_combination = self;
        format!("Invalid combination of uploadID marker '{}' and marker '{}'", invalid_upload_idkey_combination.upload_id_marker, invalid_upload_idkey_combination.key_marker)
    }
}

impl std::fmt::Display for InvalidUploadIDKeyCombination {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for InvalidUploadIDKeyCombination {}
