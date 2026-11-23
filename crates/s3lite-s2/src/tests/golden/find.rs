use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Find {
    pub(super) offset: i64,
    pub(super) compressed: i64,
    pub(super) uncompressed: i64,
}
