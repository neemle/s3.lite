//! Encoding into byte vectors: every `append_*` takes the output vec and returns it with the object appended, always
//! in the smallest width tinylib/msgp chooses.
use crate::values::wire_string_to_bytes;
use crate::read::{read_map_header_bytes, read_string_bytes};
use anyhow::Result;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub fn append_nil(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.push(0xc0);
    bytes
}

pub fn append_bool(mut bytes: Vec<u8>, value: bool) -> Vec<u8> {
    bytes.push(if value { 0xc3 } else { 0xc2 });
    bytes
}

/// Appends a collection header: the fix form (`fixed` marker plus count) up to 15 entries, then the 16 and 32 bit forms.
fn append_count_header(mut bytes: Vec<u8>, size: u32, fixed: u8, wide: u8) -> Vec<u8> {
    if size <= 15 {
        bytes.push(fixed | size as u8);
    } else if size <= u16::MAX as u32 {
        bytes.push(wide);
        bytes.extend_from_slice(&(size as u16).to_be_bytes());
    } else {
        bytes.push(wide + 1);
        bytes.extend_from_slice(&size.to_be_bytes());
    }
    bytes
}

pub fn append_map_header(bytes: Vec<u8>, size: u32) -> Vec<u8> {
    append_count_header(bytes, size, 0x80, 0xde)
}

pub fn append_array_header(bytes: Vec<u8>, size: u32) -> Vec<u8> {
    append_count_header(bytes, size, 0x90, 0xdc)
}

pub fn append_int64(mut bytes: Vec<u8>, value: i64) -> Vec<u8> {
    if (-32..=i8::MAX as i64).contains(&value) {
        bytes.push(value as i8 as u8);
    } else if let Ok(narrow) = i8::try_from(value) {
        bytes.push(0xd0);
        bytes.push(narrow as u8);
    } else if let Ok(narrow) = i16::try_from(value) {
        bytes.push(0xd1);
        bytes.extend_from_slice(&narrow.to_be_bytes());
    } else if let Ok(narrow) = i32::try_from(value) {
        bytes.push(0xd2);
        bytes.extend_from_slice(&narrow.to_be_bytes());
    } else {
        bytes.push(0xd3);
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

pub fn append_int(bytes: Vec<u8>, value: i64) -> Vec<u8> {
    append_int64(bytes, value)
}

pub fn append_int32(bytes: Vec<u8>, value: i32) -> Vec<u8> {
    append_int64(bytes, value as i64)
}

pub fn append_uint64(mut bytes: Vec<u8>, value: u64) -> Vec<u8> {
    if value <= i8::MAX as u64 {
        bytes.push(value as u8);
    } else if let Ok(narrow) = u8::try_from(value) {
        bytes.push(0xcc);
        bytes.push(narrow);
    } else if let Ok(narrow) = u16::try_from(value) {
        bytes.push(0xcd);
        bytes.extend_from_slice(&narrow.to_be_bytes());
    } else if let Ok(narrow) = u32::try_from(value) {
        bytes.push(0xce);
        bytes.extend_from_slice(&narrow.to_be_bytes());
    } else {
        bytes.push(0xcf);
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

pub fn append_uint(bytes: Vec<u8>, value: u64) -> Vec<u8> {
    append_uint64(bytes, value)
}

pub fn append_uint32(bytes: Vec<u8>, value: u32) -> Vec<u8> {
    append_uint64(bytes, value as u64)
}

pub fn append_uint8(bytes: Vec<u8>, value: u8) -> Vec<u8> {
    append_uint64(bytes, value as u64)
}

pub fn append_float64(mut bytes: Vec<u8>, value: f64) -> Vec<u8> {
    bytes.push(0xcb);
    bytes.extend_from_slice(&value.to_bits().to_be_bytes());
    bytes
}

pub fn append_float32(mut bytes: Vec<u8>, value: f32) -> Vec<u8> {
    bytes.push(0xca);
    bytes.extend_from_slice(&value.to_bits().to_be_bytes());
    bytes
}

pub fn append_duration(bytes: Vec<u8>, nanoseconds: i64) -> Vec<u8> {
    append_int64(bytes, nanoseconds)
}

pub fn append_bytes(mut bytes: Vec<u8>, data: &[u8]) -> Vec<u8> {
    if let Ok(size) = u8::try_from(data.len()) {
        bytes.push(0xc4);
        bytes.push(size);
    } else if let Ok(size) = u16::try_from(data.len()) {
        bytes.push(0xc5);
        bytes.extend_from_slice(&size.to_be_bytes());
    } else {
        bytes.push(0xc6);
        bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }
    bytes.extend_from_slice(data);
    bytes
}

/// Appends a str object; a String made from the reference string bytes (`wire_string_from_bytes`) goes back out as the
/// same bytes.
pub fn append_string(bytes: Vec<u8>, text: &str) -> Vec<u8> {
    append_string_from_bytes(bytes, &wire_string_to_bytes(text))
}

pub fn append_string_from_bytes(mut bytes: Vec<u8>, source: &[u8]) -> Vec<u8> {
    let size = source.len();
    if size < 32 {
        bytes.push(0xa0 | size as u8);
    } else if let Ok(narrow) = u8::try_from(size) {
        bytes.push(0xd9);
        bytes.push(narrow);
    } else if let Ok(narrow) = u16::try_from(size) {
        bytes.push(0xda);
        bytes.extend_from_slice(&narrow.to_be_bytes());
    } else {
        bytes.push(0xdb);
        bytes.extend_from_slice(&(size as u32).to_be_bytes());
    }
    bytes.extend_from_slice(source);
    bytes
}

/// Appends a time.Time as the msgp extension 5 (12 bytes: seconds, nanoseconds). The default `Timestamp` is the
/// reference's zero time, so the encoding is what the reference writes for `time.Time{}`.
pub fn append_time(mut bytes: Vec<u8>, time: impl Into<Timestamp>) -> Vec<u8> {
    let timestamp = time.into().0;
    bytes.extend_from_slice(&[0xc7, 12, 5]);
    bytes.extend_from_slice(&timestamp.timestamp().to_be_bytes());
    bytes.extend_from_slice(&timestamp.timestamp_subsec_nanos().to_be_bytes());
    bytes
}

/// [`append_time`] for a `time.Time` field (the name the generated code uses).
pub fn append_wire_time(bytes: Vec<u8>, timestamp: Timestamp) -> Vec<u8> {
    append_time(bytes, timestamp)
}

pub fn append_map_str_str(mut bytes: Vec<u8>, map: &HashMap<String, String>) -> Vec<u8> {
    bytes = append_map_header(bytes, map.len() as u32);
    for (key, value) in map {
        bytes = append_string(bytes, key);
        bytes = append_string(bytes, value);
    }
    bytes
}

pub fn read_map_str_str_bytes(bytes: &[u8]) -> Result<(HashMap<String, String>, &[u8])> {
    let (size, mut rest) = read_map_header_bytes(bytes)?;
    // the header check guarantees two bytes per entry: the capacity never comes from the declared size alone
    let mut map = HashMap::with_capacity(size as usize);
    for _ in 0..size {
        let (key, remaining) = read_string_bytes(rest)?;
        let (value, remaining) = read_string_bytes(remaining)?;
        map.insert(key, value);
        rest = remaining;
    }
    Ok((map, rest))
}
