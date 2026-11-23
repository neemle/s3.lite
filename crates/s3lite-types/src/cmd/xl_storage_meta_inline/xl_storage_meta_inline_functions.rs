use s3lite_msgp as msgp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Reads one key/value entry of the inline data map: (key, value, rest). None when either part is malformed.
pub(super) fn read_entry(buffer: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (key, rest) = msgp::read_map_key_zc(buffer).ok()?;
    let (value, rest) = msgp::read_bytes_zc(rest).ok()?;
    Some((key, value, rest))
}

pub(super) fn inline_data_error(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("xlMetaInlineData: {}", err)
}

/// Appends the keys of the `sz` entries in `buf` to `keys`, stopping at the first malformed entry.
pub(super) fn collect_keys(mut buffer: &[u8], size: u32, keys: &mut Vec<String>) -> Result<()> {
    for i in 0..size {
        let (key, rest) = msgp::read_map_key_zc(buffer)?;
        if key.len() == 0 {
            return Err(anyhow!("xlMetaInlineData: key {} is length 0", i));
        }
        keys.push(String::from_utf8_lossy(key).into_owned());
        // Skip data...
        (_, buffer) = msgp::read_bytes_zc(rest)?;
    }
    Ok(())
}

/// The predicate telling whether an entry key is one of `keys`; a hash set pays off for many keys and entries.
pub(super) fn remove_key_matcher(keys: &[&str], size: u32) -> Box<dyn Fn(&[u8]) -> bool> {
    // Copy if big number of compares...
    if keys.len() > 5 && size > 5 {
        let m_keys: HashSet<String> = keys.iter().map(std::string::ToString::to_string).collect();
        return Box::new(move |key: &[u8]| -> bool { m_keys.contains(&*String::from_utf8_lossy(key)) });
    }
    let keys2: Vec<String> = keys.iter().map(std::string::ToString::to_string).collect();
    Box::new(move |key: &[u8]| -> bool { keys2.iter().any(|k| k.as_bytes() == key) })
}
