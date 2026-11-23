use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;
use crate::tests::golden::case::Case;

#[derive(Deserialize)]
pub(super) struct Manifest {
    pub(super) cases: Vec<Case>,
}
