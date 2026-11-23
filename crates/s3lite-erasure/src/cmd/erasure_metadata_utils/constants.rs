use s3lite_types::cmd::storage_errors::{BASE_IGNORED_ERRS, StorageError};
use crate::cmd::erasure_metadata_utils::IgnoredErrsList;

pub static OBJECT_OP_IGNORED_ERRS: std::sync::LazyLock<IgnoredErrsList> = std::sync::LazyLock::new(|| {
    let extra = [StorageError::DiskAccessDenied, StorageError::UnformattedDisk, StorageError::DiskOngoingReq];
    let ignored = BASE_IGNORED_ERRS.iter().chain(extra.iter()).map(|matcher| &*Box::leak(Box::new(*matcher)) as &'static dyn s3lite_errkit::ErrMatch);
    IgnoredErrsList(ignored.collect())
});
