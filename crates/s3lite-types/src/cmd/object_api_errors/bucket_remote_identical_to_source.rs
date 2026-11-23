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
use crate::cmd::object_api_errors::generic_error::GenericError;

// BucketRemoteIdenticalToSource remote already exists for this target type.
#[derive(Debug, Clone, Default)]
pub struct BucketRemoteIdenticalToSource {
    pub generic_error: GenericError,
    pub endpoint: String,
}

impl std::ops::Deref for BucketRemoteIdenticalToSource {
    type Target = GenericError;
    fn deref(&self) -> &GenericError { &self.generic_error }
}

impl BucketRemoteIdenticalToSource {
pub fn error(&self) -> String {
        let bucket_remote_identical_to_source = self;
        format!("Remote service endpoint {} is self referential to current cluster", bucket_remote_identical_to_source.endpoint)
    }
}

impl std::fmt::Display for BucketRemoteIdenticalToSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for BucketRemoteIdenticalToSource {}
