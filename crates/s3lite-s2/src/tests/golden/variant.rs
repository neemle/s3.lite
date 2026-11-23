use crate as s2;
use std::io::Read;
use std::path::PathBuf;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use crate::tests::Sink;
use s3lite_rt::block_on;

pub(super) type Variant = (&'static str, Vec<u8>, Vec<s2::WriterOption>);
