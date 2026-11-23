use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;
use crate::tests::golden::plain::Plain;
use crate::tests::golden::find::Find;

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Case {
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) file: String,
    pub(super) plain: Plain,
    pub(super) sha256: String,
    pub(super) opts: String,
    #[serde(default)]
    pub(super) index_file: Option<String>,
    #[serde(default)]
    pub(super) index_stripped_file: Option<String>,
    #[serde(default)]
    pub(super) index_total_uncompressed: i64,
    #[serde(default)]
    pub(super) index_total_compressed: i64,
    #[serde(default)]
    pub(super) finds: Vec<Find>,
}
