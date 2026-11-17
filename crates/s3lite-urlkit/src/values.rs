//! `url.Values`: a query / form multimap and the strict query parser.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
    pub fn Get<K: AsRef<str>>(&self, key: K) -> String {
        self.0.get(key.as_ref()).and_then(|v| v.first()).cloned().unwrap_or_default()
    }

    /// Set sets the key to value, replacing any existing values.
    pub fn Set<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.insert(key.as_ref().to_string(), vec![value.as_ref().to_string()]);
    }

    /// Add appends the value to the values of key.
    pub fn Add<K: AsRef<str>, V: AsRef<str>>(&mut self, key: K, value: V) {
        self.0.entry(key.as_ref().to_string()).or_default().push(value.as_ref().to_string());
    }

    pub fn Del<K: AsRef<str>>(&mut self, key: K) {
        self.0.remove(key.as_ref());
    }

    pub fn Has<K: AsRef<str>>(&self, key: K) -> bool {
        self.0.contains_key(key.as_ref())
    }

    /// Values returns all values of key (Go: `v[key]`).
    pub fn Values<K: AsRef<str>>(&self, key: K) -> Vec<String> {
        self.0.get(key.as_ref()).cloned().unwrap_or_default()
    }

    /// Encode encodes the values as "bar=baz&foo=quux", sorted by key (the SigV4 canonical query before the `+` fix).
    pub fn Encode(&self) -> String {
        let mut keys: Vec<&String> = self.0.keys().collect();
        keys.sort();
        let mut pairs: Vec<String> = Vec::new();
        for k in keys {
            let ke = s3_escape(k);
            pairs.extend(self.0[k].iter().map(|v| format!("{}={}", ke, s3_escape(v))));
        }
        pairs.join("&")
    }
}

impl From<HashMap<String, Vec<String>>> for Values {
    fn from(m: HashMap<String, Vec<String>>) -> Self {
        Values(m)
    }
}

impl From<&HashMap<String, Vec<String>>> for Values {
    fn from(m: &HashMap<String, Vec<String>>) -> Self {
        Values(m.clone())
    }
}

impl From<Values> for HashMap<String, Vec<String>> {
    fn from(v: Values) -> Self {
        v.0
    }
}

impl<K: Into<String>, const N: usize> From<[(K, Vec<String>); N]> for Values {
    fn from(a: [(K, Vec<String>); N]) -> Self {
        Values(a.into_iter().map(|(k, v)| (k.into(), v)).collect())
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
    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
    let k = unescape(k, Mode::Query).map_err(|e| e.to_string())?;
    let v = unescape(v, Mode::Query).map_err(|e| e.to_string())?;
    Ok((k, v))
}

/// Parses the query, continuing past malformed pairs (they are skipped); returns the values and the first error.
pub fn ParseQueryPartial(query: &str) -> (Values, Option<anyhow::Error>) {
    let mut m = Values::new();
    let mut first: Option<String> = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        match parse_pair(pair) {
            Ok((k, v)) => m.0.entry(k).or_default().push(v),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    (m, first.map(|e| anyhow!("{}", e)))
}

/// url.ParseQuery: the values, or the first error.
pub fn ParseQuery(query: &str) -> Result<Values> {
    match ParseQueryPartial(query) {
        (m, None) => Ok(m),
        (_, Some(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_is_sorted_and_s3_escaped() {
        let mut v = Values::new();
        v.Add("z", "1");
        v.Add("a b", "x*y");
        v.Add("a b", "2");
        assert_eq!(v.Encode(), "a+b=x%2Ay&a+b=2&z=1");
    }

    #[test]
    fn parse_skips_bad_pairs_and_reports_the_first_error() {
        let (v, e) = ParseQueryPartial("a=1&b=%zz&c=3;d&e");
        assert_eq!((v.Get("a"), v.Get("b"), v.Has("c"), v.Has("e")), ("1".into(), String::new(), false, true));
        assert!(e.unwrap().to_string().contains("invalid URL escape"));
    }
}
