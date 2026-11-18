//! `url.Values`: a query / form multimap and the strict query parser.
#![warn(unused_must_use)]
use crate::escape::{s3_escape, unescape, Mode};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

/// Values maps a string key to a list of values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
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

    pub fn delete_key<K: AsRef<str>>(&mut self, key: K) {
        self.0.remove(key.as_ref());
    }

    pub fn has<K: AsRef<str>>(&self, key: K) -> bool {
        self.0.contains_key(key.as_ref())
    }

    /// Values returns all values of key (Go: `v[key]`).
    pub fn get_all_values<K: AsRef<str>>(&self, key: K) -> Vec<String> {
        self.0.get(key.as_ref()).cloned().unwrap_or_default()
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

impl From<HashMap<String, Vec<String>>> for Values {
    fn from(map: HashMap<String, Vec<String>>) -> Self {
        Values(map)
    }
}

impl From<&HashMap<String, Vec<String>>> for Values {
    fn from(map: &HashMap<String, Vec<String>>) -> Self {
        Values(map.clone())
    }
}

impl From<Values> for HashMap<String, Vec<String>> {
    fn from(values: Values) -> Self {
        values.0
    }
}

impl<K: Into<String>, const N: usize> From<[(K, Vec<String>); N]> for Values {
    fn from(pairs: [(K, Vec<String>); N]) -> Self {
        Values(pairs.into_iter().map(|(k, value)| (k.into(), value)).collect())
    }
}

impl FromIterator<(String, Vec<String>)> for Values {
    fn from_iter<I: IntoIterator<Item = (String, Vec<String>)>>(iter: I) -> Self {
        Values(iter.into_iter().collect())
    }
}

impl IntoIterator for Values {
    type Item = (String, Vec<String>);
    type IntoIter = std::collections::hash_map::IntoIter<String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Values {
    type Item = (&'a String, &'a Vec<String>);
    type IntoIter = std::collections::hash_map::Iter<'a, String, Vec<String>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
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
mod tests {
    use super::*;

    #[test]
    fn encode_is_sorted_and_s3_escaped() {
        let mut values = Values::new();
        values.add_entry("z", "1");
        values.add_entry("a b", "x*y");
        values.add_entry("a b", "2");
        assert_eq!(values.encode_value(), "a+b=x%2Ay&a+b=2&z=1");
    }

    #[test]
    fn parse_skips_bad_pairs_and_reports_the_first_error() {
        let (values, error) = parse_query_partial("a=1&b=%zz&c=3;d&e");
        assert_eq!((values.get_value("a"), values.get_value("b"), values.has("c"), values.has("e")), ("1".into(), String::new(), false, true));
        assert!(error.unwrap().to_string().contains("invalid URL escape"));
    }
}
