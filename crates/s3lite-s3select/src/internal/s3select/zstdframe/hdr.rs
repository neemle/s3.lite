use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use xxhash_rust::xxh64::Xxh64;
use zstd::stream::raw::Operation;
use crate::internal::s3select::zstdframe::constants::{FCS_UNKNOWN, MAX_DECODED, MAX_WINDOW, MIN_WINDOW};
use crate::internal::s3select::zstdframe::other_libzstd::{libzstd_header, other};
use crate::internal::s3select::zstdframe::frame::Frame;

/// The fields of a frame header as they were read.
pub(super) struct Hdr {
    pub(super) fhd: u8,
    pub(super) single: bool,
    pub(super) window: u64,
    pub(super) dict: Vec<u8>,
    pub(super) fcs: Vec<u8>,
}

impl Hdr {
// the frame content size field (FCS_UNKNOWN when there is none)
    fn content_size(&self) -> u64 {
        let raw = &self.fcs;
        match raw.len() {
            0 => FCS_UNKNOWN,
            1 => raw[0] as u64,
            2 => (raw[0] as u64 | (raw[1] as u64) << 8) + 256,
            4 => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as u64,
            _ => u64::from_le_bytes(raw[..8].try_into().expect("8 bytes")),
        }
    }

// the window; a single segment frame has the size of its content
    fn window_size(&self, fcs: u64) -> Result<u64, CompErr> {
        if self.window > MAX_WINDOW {
            return Err(CompErr::ZstdWindowSizeExceeded);
        }
        // (the window descriptor of a frame that is not a single segment is not zero: it is at least 1 KiB)
        if self.single {
            if fcs.max(MIN_WINDOW) > MAX_DECODED {
                return Err(other("decompressed size exceeds configured limit"));
            }
            return Ok(fcs.max(MIN_WINDOW));
        }
        Ok(self.window)
    }

// the checks of frameDec.reset after the fields are read, and those of the stream decoder
    pub(super) fn into_frame(self) -> Result<Frame, CompErr> {
        let fcs = self.content_size();
        let window = self.window_size(fcs)?;
        // setDict: only a non zero id is an error, there are no dictionaries
        if self.dict.iter().any(|&byte| byte != 0) {
            return Err(CompErr::ZstdUnknownDictionary);
        }
        if window > MAX_WINDOW {
            return Err(other("decompressed size exceeds configured limit"));
        }
        let (has_crc, header) = (self.fhd & (1 << 2) != 0, libzstd_header(window));
        Ok(Frame {
            window,
            fcs,
            has_crc,
            crc: Xxh64::new(0),
            decoded: 0,
            header,
        })
    }
}
