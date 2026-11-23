use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use xxhash_rust::xxh64::Xxh64;
use zstd::stream::raw::Operation;

pub(super) fn other(text: &str) -> CompErr {
    CompErr::Other(text.to_string())
}

// a frame header (magic, no flags, window descriptor) for a window of at least `window` bytes
pub(super) fn libzstd_header(window: u64) -> Vec<u8> {
    let wd = (0u8..32)
        .flat_map(|exponent| (0u8..8).map(move |mantissa| (exponent, mantissa)))
        .find(|&(exponent, mantissa)| {
            let base = 1u64 << (10 + exponent as u32);
            base + (base / 8) * mantissa as u64 >= window
        })
        .map_or(0xff, |(exponent, mantissa)| exponent << 3 | mantissa);
    vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, wd]
}

// libzstd text -> klauspost's error (the framing was checked here: a frame the magic, the window and the dictionary of
// which libzstd could refuse never gets to it)
pub(super) fn zstd_err(error: &std::io::Error) -> CompErr {
    CompErr::Other(error.to_string())
}
