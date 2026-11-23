use s3lite_msgp as msgp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use crate::cmd::xl_storage_meta_inline::constants::XL_META_INLINE_DATA_VER;
use crate::cmd::xl_storage_meta_inline::xl_storage_meta_inline_functions::{collect_keys, inline_data_error, read_entry, remove_key_matcher};

// xlMetaInlineData is serialized data in [string][]byte pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "xlMetaInlineData")]
pub struct XlMetaInlineData(pub Vec<u8>);

impl std::ops::Deref for XlMetaInlineData {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        &self.0
    }
}

impl std::ops::DerefMut for XlMetaInlineData {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        &mut self.0
    }
}

impl From<Vec<u8>> for XlMetaInlineData {
    fn from(value: Vec<u8>) -> Self {
        XlMetaInlineData(value)
    }
}

impl XlMetaInlineData {
// versionOK returns whether the version is ok.
    pub(crate) fn version_ok(&self) -> bool {
        let x = &self.0;
        if x.len() == 0 {
            return true;
        }
        x[0] > 0 && x[0] <= XL_META_INLINE_DATA_VER
    }

// afterVersion returns the payload after the version, if any.
    pub(crate) fn after_version(&self) -> &[u8] {
        let x = &self.0;
        if x.len() == 0 {
            return &x[..];
        }
        &x[1..]
    }

// find the data with key s.
    // Returns nil if not for or an error occurs.
    pub fn find(&self, key: &str) -> Option<&[u8]> {
        let x = self;
        if x.len() == 0 || !x.version_ok() {
            return None;
        }
        let (size, mut buffer) = msgp::read_map_header_bytes(x.after_version()).ok()?;
        if size == 0 {
            return None;
        }
        for _ in 0..size {
            let (found, value, rest) = read_entry(buffer)?;
            if found == key.as_bytes() {
                return Some(value);
            }
            // Skip it
            buffer = rest;
        }
        None
    }

// validate checks if the data is valid.
    // It does not check integrity of the stored data.
    pub fn validate(&self) -> Result<()> {
        let x = self;
        if x.len() == 0 {
            return Ok(());
        }

        if !x.version_ok() {
            return Err(anyhow!("xlMetaInlineData: unknown version 0x{:x}", x[0]));
        }

        let (size, mut buffer) = msgp::read_map_header_bytes(x.after_version()).map_err(inline_data_error)?;

        for i in 0..size {
            let (key, rest) = msgp::read_map_key_zc(buffer).map_err(inline_data_error)?;
            if key.len() == 0 {
                return Err(anyhow!("xlMetaInlineData: key {} is length 0", i));
            }
            (_, buffer) = msgp::read_bytes_zc(rest).map_err(inline_data_error)?;
        }

        Ok(())
    }

// repair will copy all seemingly valid data entries from a corrupted set.
    // This does not ensure that data is correct, but will allow all operations to complete.
    pub(crate) fn repair(&mut self) {
        let x = self;
        let data = x.clone();
        if data.len() == 0 {
            return;
        }

        if !data.version_ok() {
            *x = XlMetaInlineData(Vec::new());
            return;
        }

        let Ok((size, mut buffer)) = msgp::read_map_header_bytes(data.after_version()) else {
            *x = XlMetaInlineData(Vec::new());
            return;
        };

        // Remove all current data
        let mut keys: Vec<&[u8]> = Vec::with_capacity(size as usize);
        let mut values: Vec<&[u8]> = Vec::with_capacity(size as usize);
        for _ in 0..size {
            let Some((key, value, rest)) = read_entry(buffer) else {
                break;
            };
            if key.len() == 0 {
                break;
            }
            buffer = rest;
            keys.push(key);
            values.push(value);
        }
        x.serialize(-1, &keys, &values);
    }

// validate checks if the data is valid.
    // It does not check integrity of the stored data.
    pub fn list(&self) -> (Vec<String>, Result<()>) {
        // Go signature: ([]string, error)
        let x = self;
        if x.len() == 0 {
            return (Vec::new(), Ok(()));
        }
        if !x.version_ok() {
            return (Vec::new(), Err(anyhow!("xlMetaInlineData: unknown version")));
        }

        let (size, buffer) = match msgp::read_map_header_bytes(x.after_version()) {
            Ok(value) => value,
            Err(error) => return (Vec::new(), Err(error.into())),
        };
        let mut keys: Vec<String> = Vec::with_capacity(size as usize);
        let res = collect_keys(buffer, size, &mut keys);
        (keys, res)
    }

// serialize will serialize the provided keys and values.
    // The function will panic if keys/value slices aren't of equal length.
    // Payload size can give an indication of expected payload size.
    // If plSize is <= 0 it will be calculated.
    pub fn serialize(&mut self, pl_size: isize, keys: &[&[u8]], values: &[&[u8]]) {
        let x = self;
        let mut pl_size = pl_size;
        if keys.len() != values.len() {
            panic!("xlMetaInlineData.serialize: keys/value number mismatch");
        }
        if keys.len() == 0 {
            *x = XlMetaInlineData(Vec::new());
            return;
        }
        if pl_size <= 0 {
            pl_size = (1 + msgp::MAP_HEADER_SIZE) as isize;
            for i in 0..keys.len() {
                pl_size += (keys[i].len() + values[i].len() + msgp::STRING_PREFIX_SIZE + msgp::ARRAY_HEADER_SIZE) as isize;
            }
        }
        let mut payload: Vec<u8> = Vec::with_capacity(pl_size as usize);
        payload.push(XL_META_INLINE_DATA_VER);
        payload = msgp::append_map_header(payload, keys.len() as u32);
        for i in 0..keys.len() {
            payload = msgp::append_string_from_bytes(payload, keys[i]);
            payload = msgp::append_bytes(payload, values[i]);
        }
        *x = XlMetaInlineData(payload);
    }

// entries returns the number of entries in the data.
    pub fn entries(&self) -> usize {
        let x = self;
        if x.len() == 0 || !x.version_ok() {
            return 0;
        }
        let size = msgp::read_map_header_bytes(x.after_version()).map(|(size, _)| size).unwrap_or(0);
        size as usize
    }

// replace will add or replace a key/value pair.
    pub fn replace(&mut self, key: &str, value: &[u8]) {
        let x = self;
        let current = x.clone();
        let in_ = current.after_version();
        let (size, mut buffer) = msgp::read_map_header_bytes(in_).unwrap_or((0, &in_[..0]));
        let mut keys: Vec<&[u8]> = Vec::with_capacity(size as usize + 1);
        let mut values: Vec<&[u8]> = Vec::with_capacity(size as usize + 1);

        // Version plus header...
        let mut pl_size: isize = (1 + msgp::MAP_HEADER_SIZE) as isize;
        let mut replaced = false;
        for _ in 0..size {
            let Some((found, found_val, rest)) = read_entry(buffer) else {
                break;
            };
            buffer = rest;
            pl_size += (found.len() + msgp::STRING_PREFIX_SIZE + msgp::ARRAY_HEADER_SIZE) as isize;
            keys.push(found);
            if found == key.as_bytes() {
                values.push(value);
                pl_size += value.len() as isize;
                replaced = true;
            } else {
                values.push(found_val);
                pl_size += found_val.len() as isize;
            }
        }

        // Add one more.
        if !replaced {
            keys.push(key.as_bytes());
            values.push(value);
            pl_size += (key.len() + value.len() + msgp::STRING_PREFIX_SIZE + msgp::ARRAY_HEADER_SIZE) as isize;
        }

        // Reserialize...
        x.serialize(pl_size, &keys, &values);
    }
}

impl XlMetaInlineData {
// remove will remove one or more keys.
    // Returns true if any key was found.
    pub fn remove(&mut self, keys: &[&str]) -> bool {
        let x = self;
        let current = x.clone();
        let in_ = current.after_version();
        let (size, mut buffer) = msgp::read_map_header_bytes(in_).unwrap_or((0, &in_[..0]));
        let mut new_keys: Vec<&[u8]> = Vec::with_capacity(size as usize);
        let mut new_vals: Vec<&[u8]> = Vec::with_capacity(size as usize);
        let remove_key = remove_key_matcher(keys, size);

        // Version plus header...
        let mut pl_size: isize = (1 + msgp::MAP_HEADER_SIZE) as isize;
        let mut found = false;
        for _ in 0..size {
            let Some((found_key, found_val, rest)) = read_entry(buffer) else {
                break;
            };
            buffer = rest;
            if !remove_key(found_key) {
                pl_size += (msgp::STRING_PREFIX_SIZE + msgp::ARRAY_HEADER_SIZE + found_key.len() + found_val.len()) as isize;
                new_keys.push(found_key);
                new_vals.push(found_val);
            } else {
                found = true;
            }
        }
        // If not found, just return.
        if !found {
            return false;
        }
        // Reserialize (nothing left clears the data)...
        x.serialize(pl_size, &new_keys, &new_vals);
        true
    }
}
