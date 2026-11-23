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

// RemoteTargetConnectionErr remote target connection failure.
#[derive(Debug, Default, Clone)]
pub struct RemoteTargetConnectionErr {
    pub err: Option<s3lite_errkit::Shared>,
    pub bucket: String,
    pub endpoint: String,
    pub access_key: String,
}

impl RemoteTargetConnectionErr {
pub fn error(&self) -> String {
        let remote_target_connection_err = self;
        let err_str = remote_target_connection_err.err.as_ref().map(std::string::ToString::to_string).unwrap_or_default();
        if remote_target_connection_err.bucket != "" {
            return format!("Remote service endpoint offline, target bucket: {} or remote service credentials: {} invalid \n\t{}", remote_target_connection_err.bucket, remote_target_connection_err.access_key, err_str);
        }
        format!("Remote service endpoint {} not available\n\t{}", remote_target_connection_err.endpoint, err_str)
    }
}

impl std::fmt::Display for RemoteTargetConnectionErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.error()) }
}

impl std::error::Error for RemoteTargetConnectionErr {}
