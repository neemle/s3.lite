use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_time::Timestamp;
use crate::golden_common::{TempDir, gunzip, read, untar};
use serde_json::Value;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};

pub(super) struct Vol {
    pub(super) _tmp: TempDir,
    pub(super) drives: Vec<PathBuf>,
    pub(super) manifest: Value,
}
