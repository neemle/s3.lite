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

// SignatureDoesNotMatch - when content md5 does not match with what was sent from client.
#[derive(Debug, Clone, Default)]
pub struct SignatureDoesNotMatch {}

impl SignatureDoesNotMatch {
pub fn error(&self) -> String {
        "The request signature we calculated does not match the signature you provided. Check your key and signing method.".to_string()
    }
}

impl std::fmt::Display for SignatureDoesNotMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for SignatureDoesNotMatch {}
