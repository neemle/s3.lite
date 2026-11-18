//! Decoding from byte slices: every `read_*` returns the value and the bytes after it.
use crate::error::{err_short_bytes, int_overflow, recursion_error, type_err, uint_below_zero, uint_overflow, ArrayError};
use crate::go::go_string_from_bytes;
use anyhow::{anyhow, Error, Result};
use s3lite_time::Timestamp;

/// The decoded bytes must hold at least `n` bytes.
fn need(bytes: &[u8], n: usize) -> Result<()> {
    if bytes.len() < n { Err(err_short_bytes()) } else { Ok(()) }
}

/// The big-endian numbers after the marker (callers have checked the length).
fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}
fn be32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}
fn be64(bytes: &[u8]) -> u64 {
    u64::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]])
}

/// Reads a "nil" byte.
pub fn read_nil_bytes(bytes: &[u8]) -> Result<&[u8]> {
    need(bytes, 1)?;
    if bytes[0] != 0xc0 {
        return Err(type_err("nil", bytes[0]));
    }
    Ok(&bytes[1..])
}

/// Reads a collection header: the count of a fix collection (`fixed` marker, count in the low 4 bits) or of the 16 and
/// 32 bit forms (`wide` and `wide + 1`). A collection of n entries needs at least `n * min_each` bytes, so a larger
/// count is short bytes: a corrupt 32-bit count must not let callers size a collection from it
/// (`HashMap::with_capacity(4G)` aborts the process).
fn read_count_header<'a>(bytes: &'a [u8], method: &'static str, fixed: u8, wide: u8, min_each: u64) -> Result<(u32, &'a [u8])> {
    need(bytes, 1)?;
    let lead = bytes[0];
    let (count, rest) = if lead & 0xf0 == fixed {
        ((lead & 0x0f) as u32, &bytes[1..])
    } else {
        match lead.wrapping_sub(wide) {
            0 => {
                need(bytes, 3)?;
                (be16(&bytes[1..]) as u32, &bytes[3..])
            }
            1 => {
                need(bytes, 5)?;
                (be32(&bytes[1..]), &bytes[5..])
            }
            _ => return Err(type_err(method, lead)),
        }
    };
    if (count as u64) * min_each > rest.len() as u64 {
        return Err(err_short_bytes());
    }
    Ok((count, rest))
}

/// Reads a map header (the number of entries; a key and a value take two bytes at the least).
pub fn read_map_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    read_count_header(bytes, "map", 0x80, 0xde, 2)
}

/// Reads an array header (the number of elements; an element takes one byte at the least).
pub fn read_array_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    read_count_header(bytes, "array", 0x90, 0xdc, 1)
}

/// Reads the 8, 16 or 32 bit length that follows the marker `first_marker`, `first_marker + 1` or `first_marker + 2`.
fn read_wide_length<'a>(bytes: &'a [u8], first_marker: u8, method: &'static str) -> Result<(usize, &'a [u8])> {
    need(bytes, 1)?;
    match bytes[0].wrapping_sub(first_marker) {
        0 => {
            need(bytes, 2)?;
            Ok((bytes[1] as usize, &bytes[2..]))
        }
        1 => {
            need(bytes, 3)?;
            Ok((be16(&bytes[1..]) as usize, &bytes[3..]))
        }
        2 => {
            need(bytes, 5)?;
            Ok((be32(&bytes[1..]) as usize, &bytes[5..]))
        }
        _ => Err(type_err(method, bytes[0])),
    }
}

fn read_bin_header(bytes: &[u8]) -> Result<(usize, &[u8])> {
    read_wide_length(bytes, 0xc4, "bin")
}

/// The length header of a str object; a bin object is accepted as well (map keys and strings written as bin).
fn read_str_header(bytes: &[u8]) -> Result<(usize, &[u8])> {
    need(bytes, 1)?;
    let lead = bytes[0];
    if lead & 0xe0 == 0xa0 {
        return Ok(((lead & 0x1f) as usize, &bytes[1..]));
    }
    if (0xc4..=0xc6).contains(&lead) {
        return read_bin_header(bytes);
    }
    read_wide_length(bytes, 0xd9, "str")
}

/// Reads the length header of a 'bin' object.
pub fn read_bytes_header(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let (size, rest) = read_bin_header(bytes)?;
    Ok((size as u32, rest))
}

/// Reads a map key (str or bin) without copying.
pub fn read_map_key_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (size, rest) = read_str_header(bytes)?;
    need(rest, size)?;
    Ok((&rest[..size], &rest[size..]))
}

/// Reads a 'str' object (Go strings are arbitrary bytes: every byte is kept, see `go_string_from_bytes`).
pub fn read_string_bytes(bytes: &[u8]) -> Result<(String, &[u8])> {
    let (value, rest) = read_map_key_zc(bytes)?;
    Ok((go_string_from_bytes(value), rest))
}

/// Reads a 'bin' object without copying.
pub fn read_bytes_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (size, rest) = read_bin_header(bytes)?;
    need(rest, size)?;
    Ok((&rest[..size], &rest[size..]))
}

/// Reads a 'bin' object into an owned vec.
pub fn read_bytes_bytes(bytes: &[u8]) -> Result<(Vec<u8>, &[u8])> {
    let (value, rest) = read_bytes_zc(bytes)?;
    Ok((value.to_vec(), rest))
}

/// Reads a 'bin' object into `into`, which must have exactly the length of the object.
pub fn read_exact_bytes<'a>(bytes: &'a [u8], into: &mut [u8]) -> Result<&'a [u8]> {
    let (value, rest) = read_bytes_zc(bytes)?;
    if value.len() != into.len() {
        return Err(Error::new(ArrayError { wanted: into.len() as u32, got: value.len() as u32 }));
    }
    into.copy_from_slice(value);
    Ok(rest)
}

/// Reads a bool.
pub fn read_bool_bytes(bytes: &[u8]) -> Result<(bool, &[u8])> {
    need(bytes, 1)?;
    match bytes[0] {
        0xc3 => Ok((true, &bytes[1..])),
        0xc2 => Ok((false, &bytes[1..])),
        other => Err(type_err("bool", other)),
    }
}

/// The signed integer item (int8..int64, marker `lead` in 0xd0..=0xd3) at the start of `bytes`.
fn read_int_item(bytes: &[u8], lead: u8) -> Result<(i64, &[u8])> {
    match lead {
        0xd0 => {
            need(bytes, 2)?;
            Ok(((bytes[1] as i8) as i64, &bytes[2..]))
        }
        0xd1 => {
            need(bytes, 3)?;
            Ok(((be16(&bytes[1..]) as i16) as i64, &bytes[3..]))
        }
        0xd2 => {
            need(bytes, 5)?;
            Ok(((be32(&bytes[1..]) as i32) as i64, &bytes[5..]))
        }
        _ => {
            need(bytes, 9)?;
            Ok((be64(&bytes[1..]) as i64, &bytes[9..]))
        }
    }
}

/// The unsigned integer item (uint8..uint64, marker `lead` in 0xcc..=0xcf) at the start of `bytes`.
fn read_uint_item(bytes: &[u8], lead: u8) -> Result<(u64, &[u8])> {
    match lead {
        0xcc => {
            need(bytes, 2)?;
            Ok((bytes[1] as u64, &bytes[2..]))
        }
        0xcd => {
            need(bytes, 3)?;
            Ok((be16(&bytes[1..]) as u64, &bytes[3..]))
        }
        0xce => {
            need(bytes, 5)?;
            Ok((be32(&bytes[1..]) as u64, &bytes[5..]))
        }
        _ => {
            need(bytes, 9)?;
            Ok((be64(&bytes[1..]), &bytes[9..]))
        }
    }
}

/// Reads a signed integer of any width (an unsigned one that fits i64 is accepted, like tinylib).
pub fn read_int64_bytes(bytes: &[u8]) -> Result<(i64, &[u8])> {
    need(bytes, 1)?;
    let lead = bytes[0];
    if lead & 0x80 == 0 {
        return Ok((lead as i64, &bytes[1..]));
    }
    if lead & 0xe0 == 0xe0 {
        return Ok(((lead as i8) as i64, &bytes[1..]));
    }
    match lead {
        0xd0..=0xd3 => read_int_item(bytes, lead),
        0xcc..=0xcf => {
            let (unsigned, rest) = read_uint_item(bytes, lead)?;
            if unsigned > i64::MAX as u64 {
                return Err(int_overflow(unsigned as i64, 64));
            }
            Ok((unsigned as i64, rest))
        }
        _ => Err(type_err("int", lead)),
    }
}

pub fn read_int_bytes(bytes: &[u8]) -> Result<(i64, &[u8])> {
    read_int64_bytes(bytes)
}

pub fn read_int32_bytes(bytes: &[u8]) -> Result<(i32, &[u8])> {
    let (value, rest) = read_int64_bytes(bytes)?;
    let narrow = i32::try_from(value).map_err(|_| int_overflow(value, 32))?;
    Ok((narrow, rest))
}

/// Reads an unsigned integer of any width (a non-negative signed one is accepted, like tinylib).
pub fn read_uint64_bytes(bytes: &[u8]) -> Result<(u64, &[u8])> {
    need(bytes, 1)?;
    let lead = bytes[0];
    if lead & 0x80 == 0 {
        return Ok((lead as u64, &bytes[1..]));
    }
    match lead {
        0xcc..=0xcf => read_uint_item(bytes, lead),
        0xd0..=0xd3 => {
            let (value, rest) = read_int_item(bytes, lead)?;
            u64::try_from(value).map(|unsigned| (unsigned, rest)).map_err(|_| uint_below_zero(value))
        }
        _ if lead & 0xe0 == 0xe0 => Err(uint_below_zero((lead as i8) as i64)),
        _ => Err(type_err("uint", lead)),
    }
}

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

/// Maximum nesting `skip` follows before it fails (a hostile peer must not be able to abort the node). Legitimate
/// messages nest a handful of levels; the Go limit (100k) overflows a Rust thread stack on hostile input.
const MAX_SKIP_DEPTH: usize = 1_000;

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
