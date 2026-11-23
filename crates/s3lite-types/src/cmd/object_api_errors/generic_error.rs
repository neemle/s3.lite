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

// GenericError - generic object layer error.
#[derive(Debug, Default, Clone)]
pub struct GenericError {
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub err: Option<s3lite_errkit::Shared>,
}

impl GenericError {

}
