//! The internal metadata entries of a version (node 3 section 1).

use s3lite_ports::ports::transform::InternalKeys;

/// The default spellings of the internal prefix: the key that has one wins over any other name.
const DEFAULT: &str = "x-s3lite-internal-";
const DEFAULT_CAPITALISED: &str = "X-S3lite-Internal-";

/// The internal entries of one map in one letter case (node 1A section 3.3).
pub(crate) struct Internal<'call> {
    pub(crate) keys: &'call dyn InternalKeys,
    pub(crate) system: &'call [(Vec<u8>, Vec<u8>)],
    /// The case the entries are written in: `X-<Name>-Internal-`, or any other casing.
    pub(crate) capitalised: bool,
}

impl<'call> Internal<'call> {
    /// The value of the entry `name`: of the default vendor name, else of the first key in byte order.
    pub(crate) fn get(&self, name: &str) -> Option<&'call [u8]> {
        let default = if self.capitalised { DEFAULT_CAPITALISED } else { DEFAULT };
        self.system
            .iter()
            .filter_map(|(key, value)| Some((std::str::from_utf8(key).ok()?, value.as_slice())))
            .filter(|(key, _)| self.keys.internal_name(key) == Some(name) && is_capitalised(key) == self.capitalised)
            .min_by_key(|(key, _)| (key.strip_prefix(default) != Some(name), *key))
            .map(|(_, value)| value)
    }
}

fn is_capitalised(key: &str) -> bool {
    let parts = key.strip_prefix("X-").and_then(|rest| rest.split_once("-Internal-"));
    parts.is_some_and(|(vendor, _)| {
        let mut letters = vendor.chars();
        letters.next().is_some_and(|first| !first.is_ascii_lowercase())
            && letters.all(|letter| !letter.is_ascii_uppercase())
    })
}

pub(crate) fn entry(prefix: &str, name: &str, value: &str) -> (Vec<u8>, Vec<u8>) {
    (format!("{prefix}{name}").into_bytes(), value.as_bytes().to_vec())
}
