use crate::golden_common::TempDir;
use serde_json::Value;
use std::path::PathBuf;

pub(super) struct Vol {
    pub(super) _tmp: TempDir,
    pub(super) drives: Vec<PathBuf>,
    pub(super) manifest: Value,
}
