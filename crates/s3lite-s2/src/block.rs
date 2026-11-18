//! A single S2 block: the uvarint decoded length followed by literal and copy elements.
use crate::encoder::{emit_literal, encode_block};
use crate::format::{append_uvarint, err_corrupt, err_too_large, read_uvarint, MAX_BLOCK_SIZE};
use anyhow::Result;

/// Returns the encoded form of `source` (a single S2 block). Only blocks up to the 4 MiB stream block size are searched
/// for matches (the encoder's hash tables hold 32 bit positions); anything larger is stored as one literal run.
pub fn encode_value(source: &[u8]) -> Vec<u8> {
    let mut destination: Vec<u8> = Vec::with_capacity(source.len() / 2 + 16);
    append_uvarint(&mut destination, source.len() as u64);
    if source.len() <= MAX_BLOCK_SIZE {
        let mark = destination.len();
        if encode_block(&mut destination, source) {
            return destination;
        }
        destination.truncate(mark);
    }
    // Not compressible (or too small or too large): a single literal run.
    emit_literal(&mut destination, source);
    destination
}

/// The decoded length announced by the block (up to 2 GiB) and the position after the length.
pub(crate) fn decoded_len(source: &[u8]) -> Result<(usize, usize)> {
    let (length, start) = read_uvarint(source).ok_or_else(err_corrupt)?;
    if length > (1u64 << 31) {
        return Err(err_too_large());
    }
    Ok((length as usize, start))
}

/// The `length` byte little endian number at `start`.
fn read_le(source: &[u8], start: usize, length: usize) -> Result<usize> {
    if start + length > source.len() {
        return Err(err_corrupt());
    }
    Ok((0..length).fold(0usize, |accumulator, index| accumulator | (source[start + index] as usize) << (8 * index)))
}

/// The literal run at `offset` (tag 0): checks it against `source` and the decoded length and appends it to
/// `destination`; returns the position after the run.
fn decode_literal(source: &[u8], offset: usize, destination: &mut Vec<u8>, decoded_length: usize) -> Result<usize> {
    let tag_length = (source[offset] >> 2) as usize;
    let (length, start) = if tag_length < 60 { (tag_length + 1, offset + 1) } else { (read_le(source, offset + 1, tag_length - 59)? + 1, offset + tag_length - 58) };
    if start + length > source.len() || destination.len() + length > decoded_length {
        return Err(err_corrupt());
    }
    destination.extend_from_slice(&source[start..start + length]);
    Ok(start + length)
}

/// The S2 repeat code (a tag 1 copy with offset 0): its length, which is extended by 1 to 3 bytes at `start` for the
/// length codes 5, 6 and 7; returns (length, position after the extension).
fn decode_repeat_length(source: &[u8], start: usize, length_code: usize) -> Result<(usize, usize)> {
    let (extra, base) = match length_code {
        5 => (1, 8),
        6 => (2, 260),
        7 => (3, 65540),
        _ => return Ok((length_code + 4, start)),
    };
    Ok((read_le(source, start, extra)? + base, start + extra))
}

/// The copy element at `start` (tags 1 to 3): (length, offset, position after the element). `last_offset` is what an
/// S2 repeat code takes the offset from.
fn decode_copy(source: &[u8], start: usize, last_offset: usize) -> Result<(usize, usize, usize)> {
    let tag = source[start];
    let length = (tag >> 2) as usize + 1;
    match tag & 3 {
        1 => {
            let length_code = ((tag >> 2) & 7) as usize;
            let offset = (((tag as usize) & 0xe0) << 3) | read_le(source, start + 1, 1)?;
            if offset != 0 {
                return Ok((length_code + 4, offset, start + 2));
            }
            let (length, next) = decode_repeat_length(source, start + 2, length_code)?;
            Ok((length, last_offset, next))
        }
        2 => Ok((length, read_le(source, start + 1, 2)?, start + 3)),
        _ => Ok((length, read_le(source, start + 1, 4)?, start + 5)),
    }
}

/// Appends `length` bytes that start `offset` bytes back in `destination` (an overlapping copy repeats the pattern).
fn copy_back(destination: &mut Vec<u8>, offset: usize, length: usize) {
    let start = destination.len() - offset;
    if offset >= length {
        destination.extend_from_within(start..start + length);
    } else {
        for index in 0..length {
            let byte = destination[start + index];
            destination.push(byte);
        }
    }
}

/// Returns the decoded form of `source` (a single S2 or Snappy block).
pub fn decode_value(source: &[u8]) -> Result<Vec<u8>> {
    let (decoded_length, mut start) = decoded_len(source)?;
    // the length is read from the block itself (up to 2 GiB): the output grows with the bytes that really decode
    let mut destination: Vec<u8> = Vec::with_capacity(decoded_length.min(1 << 22));
    let mut last_offset: usize = 0;
    while start < source.len() {
        if source[start] & 3 == 0 {
            start = decode_literal(source, start, &mut destination, decoded_length)?;
            continue;
        }
        let (length, offset, next) = decode_copy(source, start, last_offset)?;
        start = next;
        if offset == 0 || offset > destination.len() || destination.len() + length > decoded_length {
            return Err(err_corrupt());
        }
        last_offset = offset;
        copy_back(&mut destination, offset, length);
    }
    if destination.len() != decoded_length {
        return Err(err_corrupt());
    }
    Ok(destination)
}
