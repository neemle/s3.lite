//! The constants, errors, checksum and varints of the S2 / Snappy stream and block formats.
use anyhow::{anyhow, Error};

pub(crate) const CHUNK_TYPE_COMPRESSED_DATA: u8 = 0x00;
pub(crate) const CHUNK_TYPE_UNCOMPRESSED_DATA: u8 = 0x01;
pub(crate) const CHUNK_TYPE_INDEX: u8 = 0x99;
pub(crate) const CHUNK_TYPE_PADDING: u8 = 0xfe;
pub(crate) const CHUNK_TYPE_STREAM_IDENTIFIER: u8 = 0xff;

pub(crate) const MAX_BLOCK_SIZE: usize = 4 << 20;
pub(crate) const DEFAULT_BLOCK_SIZE: usize = 1 << 20;
pub(crate) const MIN_BLOCK_SIZE: usize = 4 << 10;
pub(crate) const MAX_SNAPPY_BLOCK_SIZE: usize = 1 << 16;

/// The chunk header: the type byte and the 24 bit body length.
pub(crate) const SKIPPABLE_FRAME_HEADER: usize = 4;

pub(crate) const MAX_INDEX_ENTRIES: i64 = 1 << 16;
/// An index entry is only added when it is at least this far (uncompressed) from the previous one.
pub(crate) const MIN_INDEX_DIST: i64 = 1 << 20;

pub(crate) const MAGIC_CHUNK: &[u8] = b"\xff\x06\x00\x00S2sTwO";
pub(crate) const MAGIC_BODY: &[u8] = b"S2sTwO";
pub(crate) const MAGIC_BODY_SNAPPY: &[u8] = b"sNaPpY";
pub(crate) const S2_INDEX_HEADER: &[u8] = b"s2idx\x00";
pub(crate) const S2_INDEX_TRAILER: &[u8] = b"\x00xdi2s";

pub(crate) fn err_corrupt() -> Error {
    anyhow!("s2: corrupt input")
}
pub(crate) fn err_crc() -> Error {
    anyhow!("s2: corrupt input, crc mismatch")
}
pub(crate) fn err_too_large() -> Error {
    anyhow!("s2: decoded block is too large")
}
pub(crate) fn err_unsupported() -> Error {
    anyhow!("s2: unsupported input")
}
pub(crate) fn err_unexpected_eof() -> Error {
    Error::new(s3lite_errkit::unexpected_eof())
}
pub(crate) fn err_eof() -> Error {
    Error::new(s3lite_errkit::StreamEnd)
}

/// The masked CRC-32C of a chunk body.
pub(crate) fn crc(bytes: &[u8]) -> u32 {
    let checksum = crc32c::crc32c(bytes);
    ((checksum >> 15) | (checksum << 17)).wrapping_add(0xa282ead8)
}

/// The body length of the chunk whose 4 byte header starts `bytes`.
pub(crate) fn chunk_length(header: &[u8]) -> usize {
    header[1] as usize | (header[2] as usize) << 8 | (header[3] as usize) << 16
}

/// Writes a chunk body length into the header at the start of `header`.
pub(crate) fn set_chunk_length(header: &mut [u8], length: usize) {
    header[1] = length as u8;
    header[2] = (length >> 8) as u8;
    header[3] = (length >> 16) as u8;
}

pub(crate) fn append_uvarint(bytes: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        bytes.push((value as u8) | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
}

/// The unsigned varint at the start of `bytes` and its length, `None` when it is cut off or longer than 10 bytes.
pub(crate) fn read_uvarint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    for (position, &byte) in bytes.iter().take(10).enumerate() {
        if byte < 0x80 {
            return Some((value | ((byte as u64) << (7 * position)), position + 1));
        }
        value |= ((byte & 0x7f) as u64) << (7 * position);
    }
    None
}

/// Appends a zig-zag signed varint.
pub(crate) fn append_varint(bytes: &mut Vec<u8>, value: i64) {
    let mut unsigned = (value as u64) << 1;
    if value < 0 {
        unsigned = !unsigned;
    }
    append_uvarint(bytes, unsigned);
}

pub(crate) fn read_varint(bytes: &[u8]) -> Option<(i64, usize)> {
    let (unsigned, length) = read_uvarint(bytes)?;
    let mut value = (unsigned >> 1) as i64;
    if unsigned & 1 != 0 {
        value = !value;
    }
    Some((value, length))
}
