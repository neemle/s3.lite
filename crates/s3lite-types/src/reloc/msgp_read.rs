//! Small decoding helpers shared by the hand-shaped msgp `UnmarshalMsg` bodies of the relocated types.
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

/// Walks the entries of a msgp map: `field` consumes the value of one key and returns the rest of the buffer.
pub(crate) fn read_map_fields<'a>(
    bytes: &'a [u8],
    mut field: impl FnMut(&str, &'a [u8]) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (mut n, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
    while n > 0 {
        n -= 1;
        let (key, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
        bytes = field(msgp::unsafe_string(key), rest)?;
    }
    Ok(bytes)
}

/// Reads one value with `read` (errors are wrapped with `path`), hands it to `set` and returns the rest of the buffer.
pub(crate) fn read_field<'a, T>(
    bytes: &'a [u8],
    path: &[&str],
    read: impl FnOnce(&'a [u8]) -> Result<(T, &'a [u8])>,
    set: impl FnOnce(T),
) -> Result<&'a [u8]> {
    let (value, rest) = msgp::wrap(read(bytes), path)?;
    set(value);
    Ok(rest)
}
