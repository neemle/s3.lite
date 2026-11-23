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

// The object version `xl.meta` is read of: `origbucket` is the bucket the request came for when `bucket` is an
// internal one (empty otherwise), `read_data` also reads the inline data and `healing` marks a read of a heal.
#[derive(Clone, Copy)]
pub struct VersionSource<'a> {
    pub origbucket: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
    pub read_data: bool,
    pub healing: bool,
}
