//! `url.Values`: a query / form multimap and the strict query parser.
#![warn(unused_must_use)]
use crate::escape::{s3_escape, unescape, Mode};
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

/// Values maps a string key to a list of values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values(pub HashMap<String, Vec<String>>);

impl Deref for Values {
    type Target = HashMap<String, Vec<String>>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Values {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Values {
    pub fn new() -> Values {
        Values::default()
    }

    /// Get gets the first value associated with the key ("" when there is none).
    pub fn get_value<K: AsRef<str>>(&self, key: K) -> String {
        self.0.get(key.as_ref()).and_then(|values| values.first()).cloned().unwrap_or_default()
    }

    /// Set sets the key to value, replacing any existing values.
    pub fn set<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.insert(key.as_ref().to_string(), vec![value.as_ref().to_string()]);
    }

    /// Add appends the value to the values of key.
    pub fn add_entry<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.entry(key.as_ref().to_string()).or_default().push(value.as_ref().to_string());
    }

    /// Encode encodes the values as "bar=baz&foo=quux", sorted by key (the SigV4 canonical query before the `+` fix).
    pub fn encode_value(&self) -> String {
        let mut keys: Vec<&String> = self.0.keys().collect();
        keys.sort();
        let mut pairs: Vec<String> = Vec::new();
        for k in keys {
            let ke = s3_escape(k);
            pairs.extend(self.0[k].iter().map(|value| format!("{}={}", ke, s3_escape(value))));
        }
        pairs.join("&")
    }
}

impl From<&HashMap<String, Vec<String>>> for Values {
    fn from(map: &HashMap<String, Vec<String>>) -> Self {
        Values(map.clone())
    }
}

fn parse_pair(pair: &str) -> Result<(String, String), String> {
    if pair.contains(';') {
        return Err("invalid semicolon separator in query".to_string());
    }
    let (k, value) = pair.split_once('=').unwrap_or((pair, ""));
    let k = unescape(k, Mode::Query).map_err(|error| error.to_string())?;
    let value = unescape(value, Mode::Query).map_err(|error| error.to_string())?;
    Ok((k, value))
}

/// Parses the query, continuing past malformed pairs (they are skipped); returns the values and the first error.
pub fn parse_query_partial(query: &str) -> (Values, Option<anyhow::Error>) {
    let mut values = Values::new();
    let mut first: Option<String> = None;
    for pair in query.split('&').filter(|part| !part.is_empty()) {
        match parse_pair(pair) {
            Ok((k, value)) => values.0.entry(k).or_default().push(value),
            Err(error) => {
                first.get_or_insert(error);
            }
        }
    }
    (values, first.map(|error| anyhow!("{}", error)))
}

/// url.ParseQuery: the values, or the first error.
pub fn parse_query(query: &str) -> Result<Values> {
    match parse_query_partial(query) {
        (values, None) => Ok(values),
        (_, Some(error)) => Err(error),
    }
}

#[cfg(test)]
#[path = "values_tests.rs"]
mod values_tests;
