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

// Returns number of errors that occurred the most (incl. nil) and the
// corresponding error value. NB When there is more than one error value that
// occurs maximum number of times, the error value returned depends on how
// golang's map orders keys. This doesn't affect correctness as long as quorum
// value is greater than or equal to simple majority, since none of the equally
// maximal values would occur quorum or more number of times.
// The error a vote stands for: nothing (nil), a context cancellation, or the error in that slot of the input.
#[derive(Clone, Copy)]
pub(super) enum Voted {
    Nil,
    Canceled,
    Slot(usize),
}
