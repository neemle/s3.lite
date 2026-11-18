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
    pub fn new() -> Header {
        Header::default()
    }

    /// Add adds the key, value pair to the header (the key is canonicalized).
    pub fn add_entry<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.entry(canonical_mime_key(key.as_ref())).or_default().push(value.as_ref().to_string());
    }

    /// Set sets the header entries associated with key to the single element value.
    pub fn set<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.insert(canonical_mime_key(key.as_ref()), vec![value.as_ref().to_string()]);
    }

    /// Get gets the first value associated with the given key ("" if none).
    pub fn get_value<K: AsRef<str>>(&self, key: K) -> String {
        match self.0.get(&canonical_mime_key(key.as_ref())) {
            Some(values) if !values.is_empty() => values[0].clone(),
            _ => String::new(),
        }
    }

    /// Values returns all values associated with the given key.
    pub fn get_all_values<K: AsRef<str>>(&self, key: K) -> Vec<String> {
        self.0.get(&canonical_mime_key(key.as_ref())).cloned().unwrap_or_default()
    }

    /// Has reports whether the header has the given (canonicalized) key.
    pub fn has<K: AsRef<str>>(&self, key: K) -> bool {
        self.0.contains_key(&canonical_mime_key(key.as_ref()))
    }

    /// Del deletes the values associated with key.
    pub fn delete_key<K: AsRef<str>>(&mut self, key: K) {
        self.0.remove(&canonical_mime_key(key.as_ref()));
    }
}

impl From<HashMap<String, Vec<String>>> for Header {
    fn from(map: HashMap<String, Vec<String>>) -> Self {
        Header(map)
    }
}

impl From<Header> for HashMap<String, Vec<String>> {
    fn from(header: Header) -> Self {
        header.0
    }
}

impl FromIterator<(String, Vec<String>)> for Header {
    fn from_iter<T: IntoIterator<Item = (String, Vec<String>)>>(iter: T) -> Self {
        Header(iter.into_iter().collect())
    }
}

impl IntoIterator for Header {
    type Item = (String, Vec<String>);
    type IntoIter = std::collections::hash_map::IntoIter<String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Header {
    type Item = (&'a String, &'a Vec<String>);
    type IntoIter = std::collections::hash_map::Iter<'a, String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
