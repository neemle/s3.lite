//! tinylib/msgp primitives (byte slice flavour) the codecs of the grid messages are built from.
use anyhow::{anyhow, Error, Result};
use std::time::{Duration, SystemTime};

pub(crate) const UINT8_SIZE: usize = 2;
pub const UINT32_SIZE: usize = 5;
pub(crate) const UINT64_SIZE: usize = 9;
pub(crate) const BOOL_SIZE: usize = 1;
pub(crate) const NIL_SIZE: usize = 1;
pub(crate) const BYTE_SIZE: usize = UINT8_SIZE;
pub(crate) const TIME_SIZE: usize = 15;
pub const ARRAY_HEADER_SIZE: usize = 5;
pub(crate) const BYTES_PREFIX_SIZE: usize = 5;
pub const STRING_PREFIX_SIZE: usize = 5;

pub fn wrap<T>(result: Result<T>, ctx: &[&str]) -> Result<T> {
    result.map_err(|error| if ctx.is_empty() { error } else { anyhow!("{}: {}", ctx.join("/"), error) })
}

// msgp.ArrayError
pub(crate) fn array_error(wanted: u32, got: u32) -> Error {
    anyhow!("msgp: wanted array of size {wanted}; got {got}")
}

pub fn append_uint64(mut bytes: Vec<u8>, value: u64) -> Vec<u8> {
    rmp::encode::write_uint(&mut bytes, value).unwrap();
    bytes
}
pub fn append_uint32(bytes: Vec<u8>, value: u32) -> Vec<u8> {
    append_uint64(bytes, value as u64)
}
pub fn append_uint8(bytes: Vec<u8>, value: u8) -> Vec<u8> {
    append_uint64(bytes, value as u64)
}
pub fn append_bool(mut bytes: Vec<u8>, value: bool) -> Vec<u8> {
    bytes.push(if value { 0xc3 } else { 0xc2 });
    bytes
}
pub fn append_nil(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.push(0xc0);
    bytes
}
pub fn append_string(mut bytes: Vec<u8>, text: &str) -> Vec<u8> {
    rmp::encode::write_str(&mut bytes, text).unwrap();
    bytes
}
pub fn append_bytes(mut bytes: Vec<u8>, data: &[u8]) -> Vec<u8> {
    rmp::encode::write_bin(&mut bytes, data).unwrap();
    bytes
}
// msgp.AppendTime: extension 5, i64 seconds + u32 nanoseconds (12 bytes). zero time is year 1, which the Rust
// "unset" time (UNIX_EPOCH) stands for.
pub fn append_time(mut bytes: Vec<u8>, time: SystemTime) -> Vec<u8> {
    let (secs, nanos) = if time == SystemTime::UNIX_EPOCH { (-62135596800i64, 0u32) } else { split_time(time) };
    bytes.extend_from_slice(&[0xc7, 12, 5]);
    bytes.extend_from_slice(&secs.to_be_bytes());
    bytes.extend_from_slice(&nanos.to_be_bytes());
    bytes
}

fn split_time(time: SystemTime) -> (i64, u32) {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(duration) => (duration.as_secs() as i64, duration.subsec_nanos()),
        Err(error) => {
            // before the epoch: seconds floor, nanoseconds positive (the reference's Unix() /
            // Nanosecond())
            let duration = error.duration();
            let mut secs = -(duration.as_secs() as i64);
            let mut nanos = duration.subsec_nanos();
            if nanos > 0 {
                secs -= 1;
                nanos = 1_000_000_000 - nanos;
            }
            (secs, nanos)
        }
    }
}

fn short() -> Error {
    anyhow!("msgp: too few bytes left to read object")
}

pub fn is_nil(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes[0] == 0xc0
}
// bounded: a count larger than the bytes that can back it is a short read (see msgp_BoundedCount).
fn bounded(n: u32, min_each: u64, rest: &[u8]) -> Result<u32> {
    if n as u64 * min_each > rest.len() as u64 {
        return Err(short());
    }
    Ok(n)
}
pub fn read_map_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_map_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
    Ok((bounded(n, 2, reader)?, reader))
}
pub fn read_array_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_array_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
    Ok((bounded(n, 1, reader)?, reader))
}
// ReadMapKeyZC: a map key (str, bin accepted like tinylib) without copying.
pub fn read_map_key_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut reader = bytes;
    let n = match rmp::decode::read_str_len(&mut reader) {
        Ok(n) => n as usize,
        Err(_) => {
            reader = bytes;
            rmp::decode::read_bin_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize
        }
    };
    if reader.len() < n {
        return Err(short());
    }
    Ok((&reader[..n], &reader[n..]))
}
pub fn unsafe_string(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap_or("")
}
pub fn read_string_bytes(bytes: &[u8]) -> Result<(String, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_str_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize;
    if reader.len() < n {
        return Err(short());
    }
    Ok((String::from_utf8_lossy(&reader[..n]).into_owned(), &reader[n..]))
}
pub fn read_bytes_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_bin_len(&mut reader).map_err(|error| anyhow!("msgp: {error}"))? as usize;
    if reader.len() < n {
        return Err(short());
    }
    Ok((&reader[..n], &reader[n..]))
}
pub fn read_exact_bytes<'a>(bytes: &'a [u8], into: &mut [u8]) -> Result<&'a [u8]> {
    let (value, rest) = read_bytes_zc(bytes)?;
    if value.len() != into.len() {
        return Err(array_error(into.len() as u32, value.len() as u32));
    }
    into.copy_from_slice(value);
    Ok(rest)
}
pub fn read_bool_bytes(bytes: &[u8]) -> Result<(bool, &[u8])> {
    match bytes.first() {
        None => Err(short()),
        Some(0xc3) => Ok((true, &bytes[1..])),
        Some(0xc2) => Ok((false, &bytes[1..])),
        Some(other) => Err(anyhow!("msgp: attempted to decode type 0x{other:02x} with method for bool")),
    }
}
fn read_uint<T: TryFrom<u64>>(bytes: &[u8]) -> Result<(T, &[u8])> {
    let mut reader = bytes;
    let value: u64 = rmp::decode::read_int(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
    let converted = T::try_from(value).map_err(|_| anyhow!("msgp: {value} overflows the destination integer"))?;
    Ok((converted, reader))
}
pub fn read_uint64_bytes(bytes: &[u8]) -> Result<(u64, &[u8])> {
    read_uint::<u64>(bytes)
}
pub fn read_uint32_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    read_uint::<u32>(bytes)
}
pub fn read_uint8_bytes(bytes: &[u8]) -> Result<(u8, &[u8])> {
    read_uint::<u8>(bytes)
}
// msgp.ReadTimeBytes: extension 5 with 12 bytes.
pub fn read_time_bytes(bytes: &[u8]) -> Result<(SystemTime, &[u8])> {
    if bytes.len() < 15 {
        return Err(short());
    }
    if bytes[0] != 0xc7 || bytes[1] != 12 || bytes[2] != 5 {
        return Err(anyhow!("msgp: attempted to decode type 0x{:02x} with method for time", bytes[0]));
    }
    let secs = i64::from_be_bytes(bytes[3..11].try_into().unwrap());
    let nanos = u32::from_be_bytes(bytes[11..15].try_into().unwrap());
    let time = if secs == -62135596800 && nanos == 0 {
        SystemTime::UNIX_EPOCH // zero time
    } else if secs >= 0 {
        SystemTime::UNIX_EPOCH + Duration::new(secs as u64, nanos)
    } else {
        let before = Duration::new(secs.unsigned_abs(), 0).saturating_sub(Duration::from_nanos(nanos as u64));
        SystemTime::UNIX_EPOCH.checked_sub(before).unwrap_or(SystemTime::UNIX_EPOCH)
    };
    Ok((time, &bytes[15..]))
}
// msgp.Skip: skip the next object (any type).
pub fn skip(bytes: &[u8]) -> Result<&[u8]> {
    let mut reader = bytes;
    rmpv::decode::read_value(&mut reader).map_err(|error| anyhow!("msgp: {error}"))?;
    Ok(reader)
}
