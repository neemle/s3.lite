//! `http.Header` of the client API: a map from canonical header names to their values (user metadata of an upload, the
//! headers of a copy source, the headers of a download).
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::headerkey::canonical_mime_key;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

/// A header map keyed by canonical MIME names (`x-amz-meta-a` is kept as `X-Amz-Meta-A`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header(pub HashMap<String, Vec<String>>);

impl Deref for Header {
    type Target = HashMap<String, Vec<String>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Header {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Header {

    /// Add adds the key, value pair to the header (the key is canonicalized).
    pub fn add_entry<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.entry(canonical_mime_key(key.as_ref())).or_default().push(value.as_ref().to_string());
    }

}
