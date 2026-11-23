use crate::support::{context_canceled, is_err_ignored};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::{BASE_IGNORED_ERRS, StorageError};
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::xl_consts::ReadOptions;
use anyhow::anyhow;
use crate::prelude::Error;
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use crate::cmd::erasure_metadata_utils::ignored_errs_list::IgnoredErrsList;

pub static OBJECT_OP_IGNORED_ERRS: std::sync::LazyLock<IgnoredErrsList> = std::sync::LazyLock::new(|| {
    let extra = [StorageError::DiskAccessDenied, StorageError::UnformattedDisk, StorageError::DiskOngoingReq];
    let ignored = BASE_IGNORED_ERRS.iter().chain(extra.iter()).map(|matcher| &*Box::leak(Box::new(*matcher)) as &'static dyn s3lite_errkit::ErrMatch);
    IgnoredErrsList(ignored.collect())
});
