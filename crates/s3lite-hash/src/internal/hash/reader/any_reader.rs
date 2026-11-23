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
use crate::internal::hash::reader::reader::Reader;

// ---------------------------------------------------------------------------
// Rust-side stand-ins for Go interface type assertions (`src.(*Reader)`, `src.(etag.Tagger)`).
// TODO(port): etag::{NewReader, Wrap} are assumed to accept Box<dyn Read + Send> and to return
// something that implements AnyReader.
// ---------------------------------------------------------------------------
pub trait AnyReader: Read + Send {
    // _, ok := src.(etag.Tagger)
    fn is_tagger(&self) -> bool {
        false
    }
    // t.ETag() when src is an etag.Tagger
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        None
    }
    // r, ok := src.(*Reader): Some(reader) (moved out, leaving an empty shell behind) when src is a *Reader.
    fn take_hash_reader(&mut self) -> Option<Reader> {
        None
    }
}
