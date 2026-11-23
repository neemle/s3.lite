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
use crate::cmd::object_api_errors::constants::{RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES};

// RQErrType reason for read quorum error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RQErrType(pub i32);

impl RQErrType {
pub fn string(&self) -> String {
        let rqerr_type = *self;
        if rqerr_type == RQ_INSUFFICIENT_ONLINE_DRIVES {
            "InsufficientOnlineDrives".to_string()
        } else if rqerr_type == RQ_INCONSISTENT_META {
            "InconsistentMeta".to_string()
        } else {
            "Unknown".to_string()
        }
    }
}

impl std::fmt::Display for RQErrType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.string()) }
}
