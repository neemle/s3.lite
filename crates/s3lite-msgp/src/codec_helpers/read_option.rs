use crate::append::{append_array_header, append_map_header, append_nil};
use crate::error::ArrayError;
use crate::go::Nilable;
use crate::read::{
    is_nil, read_array_header_bytes, read_map_header_bytes, read_map_key_zc, read_nil_bytes, skip,
    unsafe_string,
};
use anyhow::{Error, Result};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;
use crate::codec_helpers::set_slot::SetSlot;
use crate::codec_helpers::field_decoder::FieldDecoder;

/// Reads a Go `map[K]struct{}` into a set type (replacing its content); the empty values are skipped.
pub fn read_set_into<'a, K: Default, S: SetSlot<K>>(
    bytes: &'a [u8],
    slot: &mut S,
    mut read_key: impl FnMut(&'a [u8], &mut K) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    *slot = S::default();
    for _ in 0..count {
        let mut key = K::default();
        rest = read_key(rest, &mut key)?;
        rest = skip(rest)?;
        slot.put(key);
    }
    Ok(rest)
}

fn read_wrapped_option<'a, T: Default, Holder>(
    bytes: &'a [u8],
    slot: &mut Option<Holder>,
    wrap_value: impl FnOnce(T) -> Holder,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = None;
        return read_nil_bytes(bytes);
    }
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Some(wrap_value(value));
    Ok(rest)
}

/// Reads a Go pointer into an option: nil clears it, anything else is read into a fresh value by `read`.
pub fn read_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, |value| value, read)
}

/// Like [`read_option_into`] for an option of a box.
pub fn read_boxed_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<Box<T>>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, Box::new, read)
}

/// Like [`read_option_into`] for an option of an `Arc`.
pub fn read_shared_option_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<Arc<T>>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    read_wrapped_option(bytes, slot, Arc::new, read)
}

/// Reads a value that is always present on the wire into an option field: the option is `Some` afterwards.
pub fn read_some_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Option<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Some(value);
    Ok(rest)
}

/// Reads a Go pointer into a box (the pointer is never nil on this side).
pub fn read_box_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Box<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Box::new(value);
    Ok(rest)
}

/// Reads an `allownil` Go slice or map into a [`Nilable`]: nil reads as nil, anything else as a present value.
pub fn read_nilable_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut Nilable<T>,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = Nilable::nil();
        return read_nil_bytes(bytes);
    }
    let mut value = T::default();
    let rest = read(bytes, &mut value)?;
    *slot = Nilable::new(value);
    Ok(rest)
}

/// Reads an `allownil` field: nil resets the slot to its default, anything else is read by `read`.
pub fn read_default_on_nil_into<'a, T: Default>(
    bytes: &'a [u8],
    slot: &mut T,
    read: impl FnOnce(&'a [u8], &mut T) -> Result<&'a [u8]>,
) -> Result<&'a [u8]> {
    if is_nil(bytes) {
        *slot = T::default();
        return read_nil_bytes(bytes);
    }
    read(bytes, slot)
}

/// Reads a msgp map into `target` through the field table; a key the table does not know is skipped.
pub fn read_map_fields<'a, T>(target: &mut T, bytes: &'a [u8], fields: &[FieldDecoder<T>]) -> Result<&'a [u8]> {
    Ok(read_map_fields_masked(target, bytes, fields)?.0)
}

/// Like [`read_map_fields`], and also returns the mask of the `omitempty` fields that were present.
pub fn read_map_fields_masked<'a, T>(target: &mut T, bytes: &'a [u8], fields: &[FieldDecoder<T>]) -> Result<(&'a [u8], u32)> {
    let (count, mut rest) = read_map_header_bytes(bytes)?;
    let mut seen = 0;
    for _ in 0..count {
        let (key, after_key) = read_map_key_zc(rest)?;
        let name = unsafe_string(key);
        rest = match fields.iter().find(|entry| entry.name == name) {
            Some(entry) => {
                seen |= entry.bit;
                (entry.decode)(target, after_key)?
            }
            None => skip(after_key)?,
        };
    }
    Ok((rest, seen))
}

/// Resets an `omitempty` field to its default when the map did not carry it (`msgp:clearomitted`).
pub fn clear_unless_seen<T: Default>(seen: u32, bit: u32, slot: &mut T) {
    if seen & bit == 0 {
        *slot = T::default();
    }
}
