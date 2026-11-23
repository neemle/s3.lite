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
use crate::cmd::object_api_errors::object_err_builder::ObjectErrBuilder;

// ObjectErrRule - the storage error texts that toObjectErr maps to one object layer error.
pub(super) struct ObjectErrRule {
    pub(super) texts: Vec<String>,
    pub(super) build: ObjectErrBuilder,
}
