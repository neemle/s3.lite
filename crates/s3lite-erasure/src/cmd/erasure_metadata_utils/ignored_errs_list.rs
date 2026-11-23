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

// list all errors which can be ignored in object operations.
pub struct IgnoredErrsList(pub(super) Vec<&'static dyn s3lite_errkit::ErrMatch>);

impl std::ops::Deref for IgnoredErrsList {
    type Target = [&'static dyn s3lite_errkit::ErrMatch];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
