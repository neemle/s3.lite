use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use xxhash_rust::xxh64::Xxh64;
use zstd::stream::raw::Operation;

/// What the frame header said.
pub(super) struct Frame {
    pub(super) window: u64,
    pub(super) fcs: u64,
    pub(super) has_crc: bool,
    pub(super) crc: Xxh64,
    pub(super) decoded: u64,
    // the header libzstd is shown (the first block takes it along): same window, no content size and no checksum, so
    // that the frame size and the checksum are checked here, the way klauspost does, and not by libzstd
    pub(super) header: Vec<u8>,
}
