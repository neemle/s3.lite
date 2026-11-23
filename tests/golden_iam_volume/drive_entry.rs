use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use crate::golden_common::{TempDir, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};

/// One drive's view of an object: its file info and the inline data (the erasure shard with its bitrot hash).
pub(super) type DriveEntry = (s3lite_types::cmd::FileInfo, Option<Vec<u8>>);
