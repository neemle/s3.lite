use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use xxhash_rust::xxh64::Xxh64;
use zstd::stream::raw::Operation;

pub(super) const MAX_COMPRESSED_BLOCK: usize = 128 << 10;

pub(super) const MIN_WINDOW: u64 = 1 << 10;

pub(super) const MAX_WINDOW: u64 = 64 << 20;

pub(super) const MAX_DECODED: u64 = 64 << 30;

pub(super) const FCS_UNKNOWN: u64 = u64::MAX;
