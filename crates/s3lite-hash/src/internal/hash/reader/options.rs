use parking_lot::Mutex as PMutex;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use crate::internal::hash::sha256;
use crate::internal::hash::checksum::{
    CHECKSUM_NONE, Checksum, ChecksumType, get_content_checksum, new_checksum_with_type,
};
use crate::internal::hash::errors::{
    BadDigest, ChecksumMismatch, SHA256Mismatch, SizeMismatch, SizeTooLarge, SizeTooSmall,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncRead;
use sha2::digest::DynDigest;
use tokio_util::sync::CancellationToken;
use crate::internal::{etag, ioutil};
use std::collections::HashMap;

// Options are the arguments of NewReader: the sizes, the reference MD5 and SHA256 digests and the checksum switches.
//
// If size resp. actualSize is unknown at the time of calling NewReader then it should be set to -1.
// When size is >=0 it *must* match the amount of data provided by the source.
// `disable_md5` is used by the FanOut API call mostly to disable the expensive md5sum calculation repeatedly under
// hash.Reader.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub md5_hex: String,
    pub sha256_hex: String,
    pub size: i64,
    pub actual_size: i64,
    pub disable_md5: bool,
    pub force_md5: Vec<u8>,
}
