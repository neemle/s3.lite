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
use crate::cmd::object_api_errors::object_err::{bucket_err_rules, object_err_rules, quorum_err_rules};
use crate::cmd::object_api_errors::object_err_rule::ObjectErrRule;
use crate::cmd::object_api_errors::rq_err_type::RQErrType;

// The storage errors toObjectErr converts, in the order they are matched.
pub(super) static OBJECT_ERR_RULES: std::sync::LazyLock<Vec<ObjectErrRule>> = std::sync::LazyLock::new(|| {
    let mut rules = bucket_err_rules();
    rules.extend(object_err_rules());
    rules.extend(quorum_err_rules());
    rules
});

// RQInsufficientOnlineDrives - not enough online drives.
pub const RQ_INSUFFICIENT_ONLINE_DRIVES: RQErrType = RQErrType(1 << 0);

// RQInconsistentMeta - inconsistent metadata.
pub const RQ_INCONSISTENT_META: RQErrType = RQErrType(1 << 1);
