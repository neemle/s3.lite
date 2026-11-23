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
use crate::cmd::erasure_metadata_utils::reduce_errs::shuffle_with_dist;

// shuffleDisks - shuffle input disks slice depending on the
// erasure distribution. Return shuffled slice of disks with
// their expected distribution.
pub fn shuffle_disks(disks: &[Option<Arc<dyn StorageAPI>>], distribution: &[usize]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    shuffle_with_dist::<Option<Arc<dyn StorageAPI>>>(disks, distribution)
}

// evalDisks - returns a new slice of disks where nil is set if
// the corresponding error in errs slice is not nil
pub fn eval_disks(disks: &[Option<Arc<dyn StorageAPI>>], errs: &[Option<Error>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    disks.iter().zip(errs).map(|(disk, error)| disk.clone().filter(|_| error.is_none())).collect()
}
