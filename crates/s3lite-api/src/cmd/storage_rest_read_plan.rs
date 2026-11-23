//! Sizing of the buffer behind `ReadFileHandler` (storage REST `/rfile`).
//!
//! The declared length arrives in a query argument and used to size the answer buffer before a single byte was read:
//! a peer (or anything holding a valid internode token) could make the node reserve up to 5 GiB per request with
//! `length=5368709120` against a file of a few bytes. Now the buffer is only reserved after the file itself has been
//! looked at: the range must lie inside the file (otherwise the call fails with an unexpected-EOF error without
//! allocating) and must not exceed the configurable ceiling `S3LITE_STORAGE_READ_FILE_MAX` (bytes, default 5 GiB:
//! the largest S3 part, which bounds the legacy whole-file bitrot reader this call serves). A legitimate call asks
//! for a range that exists, so its behaviour and its answer are unchanged.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::storage_rest_server::MAX_READ_FILE_LENGTH;
use crate::cmd::storage_rest_server_guard::GuardedStorage;
use s3lite_ports::ports::storage::{FileSlice, StorageAPI, StoragePath};
use s3lite_services::cmd::probe;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

/// Environment variable that overrides the largest range one `/rfile` call may ask for, in bytes.
pub(crate) const MAX_READ_FILE_LENGTH_ENV: &str = "S3LITE_STORAGE_READ_FILE_MAX";

/// The ceiling in force: the environment value when it parses to a positive number, else `maxReadFileLength`.
pub fn configured_max_read_file_length() -> i64 {
    static MAX: LazyLock<i64> = LazyLock::new(|| max_read_file_length(std::env::var(MAX_READ_FILE_LENGTH_ENV).ok().as_deref()));
    *MAX
}

/// The ceiling for a value of the environment variable: the number when it is positive, else `maxReadFileLength`.
pub(crate) fn max_read_file_length(configured: Option<&str>) -> i64 {
    configured.and_then(|value| value.trim().parse::<i64>().ok()).filter(|value| *value > 0).unwrap_or(MAX_READ_FILE_LENGTH)
}

/// The range a `/rfile` request asks for.
#[derive(Clone, Debug)]
pub(crate) struct ReadRange {
    pub volume: String,
    pub path: String,
    pub offset: i64,
    pub length: i64,
}

/// Number of bytes to reserve for `length` bytes at `offset` of a file of `size` bytes, or why the call is refused:
/// a negative or over-`max` request is `InvalidArgument`, a range that leaves the file is an unexpected EOF. Nothing
/// is sized from `length` before it passed these checks, and the sum cannot overflow.
pub fn plan_read_file(offset: i64, length: i64, size: i64, max: i64) -> Result<usize> {
    if offset < 0 || length < 0 || length > max {
        return Err(RequestError::InvalidArgument.into());
    }
    match offset.checked_add(length) {
        Some(end) if end <= size => Ok(length as usize),
        _ => Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()),
    }
}

/// The zeroed answer buffer of one `/rfile` call, reserved only for a range that exists in the file.
pub(crate) async fn reserve_read_file_buffer(state: &GuardedStorage, ctx: &Ctx, range: &ReadRange) -> Result<Vec<u8>> {
    let max = configured_max_read_file_length();
    if range.length > max || range.length < 0 || range.offset < 0 {
        return Err(RequestError::InvalidArgument.into());
    }
    if range.length == 0 {
        return Ok(Vec::new());
    }
    let stat = state.stat_info_file(ctx, range.volume.clone(), range.path.clone(), false).await;
    let size = match stat.as_ref().ok().and_then(|infos| infos.first()).filter(|info| !info.dir) {
        Some(info) => info.size,
        None => return Err(explain_unreadable(state, ctx, range, stat.err()).await),
    };
    Ok(vec![0u8; plan_read_file(range.offset, range.length, size, max)?])
}

// The file cannot be sized (missing, a directory, no access): an empty read gives the error `ReadFile` itself would
// have answered (FileNotFound, IsNotRegular, ...), so peers see the same typed error as before.
async fn explain_unreadable(state: &GuardedStorage, ctx: &Ctx, range: &ReadRange, stat_err: Option<anyhow::Error>) -> anyhow::Error {
    let probe = state.read_file(ctx, StoragePath::new(range.volume.clone(), range.path.clone()), FileSlice { offset: range.offset, buf: &mut [] }, None).await;
    probe.err().or(stat_err).unwrap_or(anyhow::Error::new(StorageError::PathNotFound))
}
