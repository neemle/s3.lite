use s3lite_types::cmd::{
    DeleteOptions, FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType,
    RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES,
};
use s3lite_time::Timestamp;
use crate::cmd::erasure_healing_common::TIME_SENTINEL;
use crate::cmd::erasure_metadata_utils::{
    OBJECT_OP_IGNORED_ERRS, eval_disks, reduce_read_quorum_errs, reduce_write_quorum_errs,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::crypto;

// Where the `xl.meta` of an object is written to the disks of a set and how many writes must succeed.
#[derive(Clone, Copy)]
pub struct MetaTarget<'a> {
    pub origbucket: &'a str,
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub quorum: i64,
}
