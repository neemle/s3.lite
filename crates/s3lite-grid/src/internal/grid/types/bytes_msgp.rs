use parking_lot::Mutex as PMutex;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, get_byte_buffer_cap};
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::bpool;
use crate::internal::grid::handlers::RoundTripper;
use crate::internal::grid::types::MSS;
use crate::internal::grid::types::constants::{MSS_POOL, URL_VALUES_POOL};
use crate::internal::grid::types::Bytes;
use crate::internal::grid::types::URLValues;
use crate::internal::grid::types::JSONPool;
use crate::internal::grid::types::NoPayload;
use crate::internal::grid::types::ArrayOf;

// NewMSS returns a new MSS.
pub fn new_mss() -> MSS {
    let mut map = MSS_POOL.get_value();
    map.clear();
    MSS(Some(map))
}

// NewMSSWith returns a new MSS with the given map.
pub fn new_mss_with(map: HashMap<String, String>) -> MSS {
    MSS(Some(map))
}

// NewBytes returns a new Bytes.
// A slice is preallocated.
pub fn new_bytes() -> Bytes {
    let mut buffer = get_byte_buffer();
    buffer.truncate(0);
    Bytes(Some(buffer))
}

// NewBytesCap returns an empty Bytes with the given capacity.
pub(crate) fn new_bytes_cap(size: usize) -> Bytes {
    Bytes(Some(get_byte_buffer_cap(size)))
}

// NewBytesWith returns a new Bytes with the provided content.
// When sent as a parameter, the caller gives up ownership of the byte slice.
// When returned as response, the handler also gives up ownership of the byte slice.
pub fn new_bytes_with(bytes: Vec<u8>) -> Bytes {
    Bytes(Some(bytes))
}

// NewBytesWithCopyOf returns a new byte slice with a copy of the provided content.
pub fn new_bytes_with_copy_of(bytes: Option<&[u8]>) -> Bytes {
    let Some(bytes) = bytes else { return Bytes(None) };
    let mut bb = new_bytes_cap(bytes.len());
    bb.0.as_mut().unwrap().extend_from_slice(bytes);
    bb
}

// NewURLValues returns a new URLValues.
pub fn new_url_values() -> URLValues {
    URLValues(Some(URL_VALUES_POOL.get_value()))
}

// NewURLValuesWith returns a new URLValues with the provided content.
pub fn new_url_values_with(values: HashMap<String, Vec<String>>) -> URLValues {
    URLValues(Some(values))
}

// NewJSONPool returns a new JSONPool.
pub fn new_json_pool<T: Default + Serialize + serde::de::DeserializeOwned>() -> Arc<JSONPool<T>> {
    let item = T::default();
    // NOTE: Go bug retained: `err != nil` then len(b) (b is empty on error).
    let size = serde_json::to_vec(&item).map_or(0, |_| 128);
    Arc::new(JSONPool {
        pool: PMutex::new(Vec::new()),
        empty_sz: size,
    })
}

// NewNoPayload returns an empty NoPayload struct.
pub fn new_no_payload() -> NoPayload {
    NoPayload {}
}

// NewArrayOf returns a new ArrayOf.
// You must provide a function that returns a new instance of T.
pub fn new_array_of<T: RoundTripper + 'static>(new_fn: impl Fn() -> T + Send + Sync + 'static) -> Arc<ArrayOf<T>> {
    Arc::new(ArrayOf {
        a_pool: PMutex::new(Vec::new()),
        e_pool: bpool::Pool { new: Some(Box::new(new_fn)), ..Default::default() },
    })
}

pub(crate) fn msgp_is_nil(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes[0] == 0xc0
}

pub(crate) fn msgp_append_nil(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.push(0xc0);
    bytes
}

pub(crate) fn msgp_append_map_header(mut bytes: Vec<u8>, n: u32) -> Vec<u8> {
    rmp::encode::write_map_len(&mut bytes, n).unwrap();
    bytes
}

pub(crate) fn msgp_append_array_header(mut bytes: Vec<u8>, n: u32) -> Vec<u8> {
    rmp::encode::write_array_len(&mut bytes, n).unwrap();
    bytes
}

pub(crate) fn msgp_append_string(mut bytes: Vec<u8>, text: &str) -> Vec<u8> {
    rmp::encode::write_str(&mut bytes, text).unwrap();
    bytes
}

pub(crate) fn msgp_append_bytes(mut bytes: Vec<u8>, data: &[u8]) -> Vec<u8> {
    rmp::encode::write_bin(&mut bytes, data).unwrap();
    bytes
}

// msgp_BoundedCount passes a decoded map/array count through only when `n * min_each` bytes can still follow: every
// array element takes at least 1 byte and every map entry at least 2. The count is the peer's claim and callers size
// collections from it (`HashMap::with_capacity(u32::MAX)` is a 392 GB allocation request that aborts the process).
pub(crate) fn msgp_bounded_count(n: u32, min_each: u64, rest: &[u8]) -> Result<u32> {
    if n as u64 * min_each > rest.len() as u64 {
        bail!("msgp: too few bytes left to read object");
    }
    Ok(n)
}

pub(crate) fn msgp_read_map_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_map_len(&mut reader).map_err(anyhow::Error::new)?;
    Ok((msgp_bounded_count(n, 2, reader)?, reader))
}

pub(crate) fn msgp_read_array_header_bytes(bytes: &[u8]) -> Result<(u32, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_array_len(&mut reader).map_err(anyhow::Error::new)?;
    Ok((msgp_bounded_count(n, 1, reader)?, reader))
}

pub(crate) fn msgp_read_string_bytes(bytes: &[u8]) -> Result<(String, &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_str_len(&mut reader).map_err(anyhow::Error::new)? as usize;
    if reader.len() < n {
        bail!("msgp: too short");
    }
    let text = String::from_utf8(reader[..n].to_vec())?;
    Ok((text, &reader[n..]))
}

pub(crate) fn msgp_read_nil_bytes(bytes: &[u8]) -> Result<&[u8]> {
    if msgp_is_nil(bytes) {
        Ok(&bytes[1..])
    } else {
        Err(anyhow!("msgp: not nil"))
    }
}

pub(crate) fn msgp_read_bytes_zc(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let mut reader = bytes;
    let n = rmp::decode::read_bin_len(&mut reader).map_err(anyhow::Error::new)? as usize;
    if reader.len() < n {
        bail!("msgp: too short");
    }
    Ok((&reader[..n], &reader[n..]))
}

// ---------------------------------------------------------------------------
// RoundTripper implementations (Go: msgp-generated Marshaler/Unmarshaler/Sizer).
// Hand written grid types delegate to their inherent msgp methods; every other
// payload type goes through serde + rmp-serde (map encoded, like msgp structs).
// ---------------------------------------------------------------------------
pub fn rt_serde_marshal<T: Serialize>(value: &T, bytes: Vec<u8>) -> Result<Vec<u8>> {
    appended(rmp_serde::to_vec_named(value), bytes)
}

/// The bytes with what a serde encoding wrote behind them, or why it could not write.
pub fn appended(encoded: std::result::Result<Vec<u8>, rmp_serde::encode::Error>, mut bytes: Vec<u8>) -> Result<Vec<u8>> {
    encoded
        .map(|written| {
            bytes.extend_from_slice(&written);
            bytes
        })
        .map_err(anyhow::Error::from)
}

pub fn rt_serde_unmarshal<'a, T: serde::de::DeserializeOwned>(value: &mut T, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let mut de = rmp_serde::Deserializer::new(std::io::Cursor::new(bytes));
    let decoded: std::result::Result<T, _> = serde::Deserialize::deserialize(&mut de);
    let pos = de.get_ref().position() as usize;
    decoded
        .map(|nv| {
            *value = nv;
            &bytes[pos..]
        })
        .map_err(anyhow::Error::from)
}

pub fn rt_serde_size<T: Serialize>(value: &T) -> usize {
    rmp_serde::to_vec_named(value).map(|bytes| bytes.len()).unwrap_or(0)
}

// bandwidth.BucketBandwidthReport: the msgp code generator cannot write a map keyed by a struct, so the generated Go
// MarshalMsg is `append(o, 0x80)` - an EMPTY map whatever the report holds - and UnmarshalMsg skips every key it reads
// (monitor_gen.go). This is the wire format of getBandwidthRPC, byte for byte (tests/golden_peer_vectors.rs); the
// report of a peer therefore never carries data, in Go and here alike.
// msgp.Skip: one value of any type, whatever it holds.
pub(super) fn msgp_skip_value(bytes: &[u8]) -> Result<&[u8]> {
    use serde::Deserialize;
    let mut rest = bytes;
    let mut de = rmp_serde::Deserializer::new(&mut rest);
    let skipped = serde::de::IgnoredAny::deserialize(&mut de).map_err(|error| anyhow!("msgp: {error}"));
    drop(de);
    skipped.map(|_| rest)
}
