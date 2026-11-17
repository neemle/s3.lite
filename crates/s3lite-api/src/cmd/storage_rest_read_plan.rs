//! Sizing of the buffer behind `ReadFileHandler` (storage REST `/rfile`).
//!
//! The declared length arrives in a query argument and used to size the answer buffer before a single byte was read:
//! a peer (or anything holding a valid internode token) could make the node reserve up to 5 GiB per request with
//! `length=5368709120` against a file of a few bytes. Now the buffer is only reserved after the file itself has been
//! looked at: the range must lie inside the file (otherwise the call fails with an unexpected-EOF error without
//! allocating) and must not exceed the configurable ceiling `S3LITE_STORAGE_READ_FILE_MAX` (bytes, default 5 GiB:
//! the largest S3 part, which bounds the legacy whole-file bitrot reader this call serves). A legitimate call asks
//! for a range that exists, so its behaviour and its answer are unchanged.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

/// Environment variable that overrides the largest range one `/rfile` call may ask for, in bytes.
pub const maxReadFileLengthEnv: &str = "S3LITE_STORAGE_READ_FILE_MAX";

/// The ceiling in force: the environment value when it parses to a positive number, else `maxReadFileLength`.
pub fn configuredMaxReadFileLength() -> i64 {
    static MAX: LazyLock<i64> = LazyLock::new(|| {
        let set = std::env::var(maxReadFileLengthEnv).ok().and_then(|v| v.trim().parse::<i64>().ok());
        set.filter(|v| *v > 0).unwrap_or(maxReadFileLength)
    });
    *MAX
}

/// The range a `/rfile` request asks for.
#[derive(Clone, Debug)]
pub struct ReadRange {
    pub volume: String,
    pub path: String,
    pub offset: i64,
    pub length: i64,
}

/// Number of bytes to reserve for `length` bytes at `offset` of a file of `size` bytes, or why the call is refused:
/// a negative or over-`max` request is `InvalidArgument`, a range that leaves the file is an unexpected EOF. Nothing
/// is sized from `length` before it passed these checks, and the sum cannot overflow.
pub fn planReadFile(offset: i64, length: i64, size: i64, max: i64) -> Result<usize> {
    if offset < 0 || length < 0 || length > max {
        return Err(RequestError::InvalidArgument.into());
    }
    match offset.checked_add(length) {
        Some(end) if end <= size => Ok(length as usize),
        _ => Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()),
    }
}

/// The zeroed answer buffer of one `/rfile` call, reserved only for a range that exists in the file.
pub async fn reserveReadFileBuffer(st: &guardedStorage, ctx: &Ctx, range: &ReadRange) -> Result<Vec<u8>> {
    let max = configuredMaxReadFileLength();
    if range.length > max || range.length < 0 || range.offset < 0 {
        return Err(RequestError::InvalidArgument.into());
    }
    if range.length == 0 {
        return Ok(Vec::new());
    }
    let stat = st.StatInfoFile(ctx, range.volume.clone(), range.path.clone(), false).await;
    let size = match stat.as_ref().ok().and_then(|infos| infos.first()).filter(|i| !i.Dir) {
        Some(info) => info.Size,
        None => return Err(explainUnreadable(st, ctx, range, stat.err()).await),
    };
    Ok(vec![0u8; planReadFile(range.offset, range.length, size, max)?])
}

// The file cannot be sized (missing, a directory, no access): an empty read gives the error `ReadFile` itself would
// have answered (FileNotFound, IsNotRegular, ...), so peers see the same typed error as before.
async fn explainUnreadable(st: &guardedStorage, ctx: &Ctx, range: &ReadRange, statErr: Option<anyhow::Error>) -> anyhow::Error {
    let probe = st.ReadFile(ctx, range.volume.clone(), range.path.clone(), range.offset, &mut [], None).await;
    match probe {
        Err(err) => err,
        Ok(_) => statErr.unwrap_or_else(|| StorageError::PathNotFound.into()),
    }
}
