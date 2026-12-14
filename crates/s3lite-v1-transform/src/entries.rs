//! The internal metadata entries of a version (node 1A section 9).

use s3lite_ports::ports::transform::InternalKeys;

/// The internal entries of one map and the prefix its writer spells them with.
pub(crate) struct Internal<'call> {
    pub(crate) keys: &'call dyn InternalKeys,
    pub(crate) system: &'call [(Vec<u8>, Vec<u8>)],
    pub(crate) written: &'call str,
}

impl<'call> Internal<'call> {
    /// The value of the entry `name`; of several spellings the written one, else the first.
    pub(crate) fn get(&self, name: &str) -> Option<&'call [u8]> {
        let mut other = None;
        for (key, value) in self.system {
            let key = std::str::from_utf8(key).unwrap_or_default();
            if self.keys.internal_name(key) != Some(name) {
                continue;
            }
            if key.starts_with(self.written) {
                return Some(value);
            }
            other = other.or(Some(value.as_slice()));
        }
        other
    }
}

pub(crate) fn entry(prefix: &str, name: &str, value: &str) -> (Vec<u8>, Vec<u8>) {
    (format!("{prefix}{name}").into_bytes(), value.as_bytes().to_vec())
}
