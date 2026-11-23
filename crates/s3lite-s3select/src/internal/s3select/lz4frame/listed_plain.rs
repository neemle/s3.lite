use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::lz4frame::constants::{P1, P2, P3, P4, P5};
use crate::internal::s3select::lz4frame::xxh32::Xxh32;

// the errors the select classifier lists (select.go) carry the sentinel identity, the rest are plain
pub(super) fn listed(text: String) -> CompErr {
    CompErr::Listed(text)
}

pub(super) fn plain(text: String) -> CompErr {
    CompErr::Other(text)
}

// Go's io.ErrUnexpectedEOF for an end of input where more is needed
pub(super) fn unexpected_eof(error: CompErr) -> CompErr {
    if error == CompErr::Eof {
        CompErr::UnexpectedEof
    } else {
        error
    }
}

pub(super) fn round(accumulator: u32, w: u32) -> u32 {
    accumulator.wrapping_add(w.wrapping_mul(P2)).rotate_left(13).wrapping_mul(P1)
}

pub(super) fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

// the 4 byte words and the single bytes that are left
pub(super) fn mix_tail(mut hash: u32, tail: &[u8]) -> u32 {
    let words = tail.len() / 4;
    for i in 0..words {
        hash = hash
            .wrapping_add(word(&tail[i * 4..]).wrapping_mul(P3))
            .rotate_left(17)
            .wrapping_mul(P4);
    }
    for &byte in &tail[words * 4..] {
        hash = hash
            .wrapping_add((byte as u32).wrapping_mul(P5))
            .rotate_left(11)
            .wrapping_mul(P1);
    }
    hash
}

pub(super) fn avalanche(mut hash: u32) -> u32 {
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(P2);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(P3);
    hash ^ (hash >> 16)
}

/// xxh32.ChecksumZero
pub(crate) fn checksum_zero(bytes: &[u8]) -> u32 {
    let mut x = Xxh32::new();
    x.write(bytes);
    x.sum32()
}

// lz4block.decodeBlock: Err(()) for every kind of damage (hasError)
pub(super) fn decode_block(source: &[u8], destination: &mut [u8], dict: &[u8]) -> Result<usize, ()> {
    // (the caller does not decode an empty block)
    let (mut si, mut di) = (0usize, 0usize);
    while si < source.len() {
        let token = source[si] as usize;
        si += 1;
        let lit = read_len(source, &mut si, token >> 4)?;
        if si + lit > source.len() || di + lit > destination.len() {
            return Err(());
        }
        destination[di..di + lit].copy_from_slice(&source[si..si + lit]);
        (si, di) = (si + lit, di + lit);
        if si == source.len() && token & 0xF == 0 {
            break;
        }
        let offset = source
            .get(si..si + 2)
            .map(|offset| u16::from_le_bytes([offset[0], offset[1]]) as usize)
            .filter(|&offset| offset != 0)
            .ok_or(())?;
        si += 2;
        let mlen = read_len(source, &mut si, token & 0xF)? + 4;
        di = copy_match(destination, dict, di, offset, mlen)?;
    }
    Ok(di)
}

// a length with the 0xF continuation bytes
fn read_len(source: &[u8], si: &mut usize, base: usize) -> Result<usize, ()> {
    let mut length = base;
    if base == 0xF {
        loop {
            let x = *source.get(*si).ok_or(())? as usize;
            *si += 1;
            length += x;
            if x != 0xFF {
                break;
            }
        }
    }
    Ok(length)
}

// the match copy, with the first part possibly in the dictionary
fn copy_match(destination: &mut [u8], dict: &[u8], mut di: usize, offset: usize, mut mlen: usize) -> Result<usize, ()> {
    if di + mlen > destination.len() {
        return Err(());
    }
    if di < offset {
        let from = (dict.len() + di).checked_sub(offset).ok_or(())?;
        let n = mlen.min(dict.len() - from);
        destination[di..di + n].copy_from_slice(&dict[from..from + n]);
        di += n;
        mlen -= n;
        // (what is left of the match starts at the offset: the dictionary was copied up to it)
        if mlen == 0 {
            return Ok(di);
        }
    }
    for _ in 0..mlen {
        destination[di] = destination[di - offset];
        di += 1;
    }
    Ok(di)
}
