use crate::error::{
    ArrayError, err_short_bytes, int_overflow, recursion_error, type_err, uint_below_zero,
    uint_overflow,
};
use crate::go::go_string_from_bytes;
use anyhow::{Error, Result, anyhow};
use s3lite_time::Timestamp;
use crate::read::read_bytes::{be16, be32, be64, need, read_array_header_bytes, read_int64_bytes, read_map_header_bytes, read_str_header, read_uint64_bytes};
use crate::read::constants::MAX_SKIP_DEPTH;

pub fn read_uint_bytes(bytes: &[u8]) -> Result<(u64, &[u8])> {
    read_uint64_bytes(bytes)
}

pub fn read_uint32_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let (value, rest) = read_uint64_bytes(bytes)?;
    let narrow = u32::try_from(value).map_err(|_| uint_overflow(value, 32))?;
    Ok((narrow, rest))
}

pub fn read_uint8_bytes(bytes: &[u8]) -> Result<(u8, &[u8])> {
    let (value, rest) = read_uint64_bytes(bytes)?;
    let narrow = u8::try_from(value).map_err(|_| uint_overflow(value, 8))?;
    Ok((narrow, rest))
}

/// Reads a float64 (a float32 is widened).
pub fn read_float64_bytes(bytes: &[u8]) -> Result<(f64, &[u8])> {
    need(bytes, 1)?;
    match bytes[0] {
        0xcb => {
            need(bytes, 9)?;
            Ok((f64::from_bits(be64(&bytes[1..])), &bytes[9..]))
        }
        0xca => {
            need(bytes, 5)?;
            Ok((f32::from_bits(be32(&bytes[1..])) as f64, &bytes[5..]))
        }
        other => Err(type_err("float64", other)),
    }
}

/// Reads a float32.
pub fn read_float32_bytes(bytes: &[u8]) -> Result<(f32, &[u8])> {
    need(bytes, 1)?;
    match bytes[0] {
        0xca => {
            need(bytes, 5)?;
            Ok((f32::from_bits(be32(&bytes[1..])), &bytes[5..]))
        }
        other => Err(type_err("float32", other)),
    }
}

/// Reads a time.Duration (int64 nanoseconds).
pub fn read_duration_bytes(bytes: &[u8]) -> Result<(i64, &[u8])> {
    read_int64_bytes(bytes)
}

/// Reads a time.Time (extension type 5: seconds and nanoseconds).
pub fn read_time_bytes(bytes: &[u8]) -> Result<(Timestamp, &[u8])> {
    need(bytes, 15)?;
    if bytes[0] != 0xc7 || bytes[1] != 12 || bytes[2] != 5 {
        return Err(type_err("time.Time", bytes[0]));
    }
    let seconds = be64(&bytes[3..]) as i64;
    let nanoseconds = be32(&bytes[11..]);
    let time = chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, nanoseconds).ok_or_else(|| anyhow!("msgp: invalid time"))?;
    Ok((Timestamp(time), &bytes[15..]))
}

/// [`read_time_bytes`] for a Go `time.Time` field (the name the generated code uses).
pub fn read_go_time_bytes(bytes: &[u8]) -> Result<(Timestamp, &[u8])> {
    read_time_bytes(bytes)
}

/// The byte slice as a string (invalid UTF-8 yields an empty string).
pub fn unsafe_string(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or("")
}

fn skip_bytes(bytes: &[u8], n: usize) -> Result<&[u8]> {
    need(bytes, n)?;
    Ok(&bytes[n..])
}

/// Skips the next object and returns the remaining bytes.
pub fn skip(bytes: &[u8]) -> Result<&[u8]> {
    skip_nested(bytes, 0)
}

fn skip_nested(bytes: &[u8], depth: usize) -> Result<&[u8]> {
    if depth > MAX_SKIP_DEPTH {
        return Err(recursion_error());
    }
    need(bytes, 1)?;
    let lead = bytes[0];
    match lead {
        0x00..=0x7f | 0xe0..=0xff | 0xc0 | 0xc2 | 0xc3 => Ok(&bytes[1..]),
        0x80..=0x8f | 0xde | 0xdf => {
            let (count, rest) = read_map_header_bytes(bytes)?;
            skip_items(rest, count as u64 * 2, depth)
        }
        0x90..=0x9f | 0xdc | 0xdd => {
            let (count, rest) = read_array_header_bytes(bytes)?;
            skip_items(rest, count as u64, depth)
        }
        0xa0..=0xbf | 0xc4..=0xc6 | 0xd9..=0xdb => {
            let (size, rest) = read_str_header(bytes)?;
            skip_bytes(rest, size)
        }
        0xc7..=0xc9 => skip_ext(bytes, lead),
        _ => match fixed_item_len(lead) {
            Some(len) => skip_bytes(bytes, len),
            None => Err(anyhow!("msgp: unknown prefix byte 0x{lead:02x}")),
        },
    }
}

fn skip_items(mut rest: &[u8], count: u64, depth: usize) -> Result<&[u8]> {
    for _ in 0..count {
        rest = skip_nested(rest, depth + 1)?;
    }
    Ok(rest)
}

/// The size of the items that have a fixed size (marker included): numbers and the fixext types.
fn fixed_item_len(marker: u8) -> Option<usize> {
    match marker {
        0xcc | 0xd0 => Some(2),
        0xcd | 0xd1 | 0xd4 => Some(3),
        0xd5 => Some(4),
        0xca | 0xce | 0xd2 => Some(5),
        0xd6 => Some(6),
        0xcb | 0xcf | 0xd3 => Some(9),
        0xd7 => Some(10),
        0xd8 => Some(18),
        _ => None,
    }
}

/// Skips an ext item with an 8, 16 or 32 bit length (markers 0xc7..=0xc9).
fn skip_ext(bytes: &[u8], marker: u8) -> Result<&[u8]> {
    match marker {
        0xc7 => {
            need(bytes, 3)?;
            skip_bytes(bytes, 3 + bytes[1] as usize)
        }
        0xc8 => {
            need(bytes, 4)?;
            skip_bytes(bytes, 4 + be16(&bytes[1..]) as usize)
        }
        _ => {
            need(bytes, 6)?;
            skip_bytes(bytes, 6 + be32(&bytes[1..]) as usize)
        }
    }
}

/// Whether the next object is a msgpack nil.
pub fn is_nil(bytes: &[u8]) -> bool {
    bytes.first() == Some(&0xc0)
}
