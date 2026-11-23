//! pkg shim `set` (owner: G5) -- pkg/set
#![warn(unused_must_use)]
use crate::prelude::Result;
use serde::Deserialize;
use base64::Engine as _;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::{Deref, DerefMut};

/// StringSet - uses map as set of strings.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringSet(pub BTreeSet<String>);

impl Deref for StringSet {
    type Target = BTreeSet<String>;
    fn deref(&self) -> &BTreeSet<String> {
        &self.0
    }
}
impl DerefMut for StringSet {
    fn deref_mut(&mut self) -> &mut BTreeSet<String> {
        &mut self.0
    }
}
impl AsRef<StringSet> for StringSet {
    fn as_ref(&self) -> &StringSet {
        self
    }
}

impl fmt::Debug for StringSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_slice())
    }
}
impl fmt::Display for StringSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl IntoIterator for StringSet {
    type Item = String;
    type IntoIter = std::collections::btree_set::IntoIter<String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
impl<'a> IntoIterator for &'a StringSet {
    type Item = &'a String;
    type IntoIter = std::collections::btree_set::Iter<'a, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl FromIterator<String> for StringSet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        StringSet(iter.into_iter().collect())
    }
}
impl From<Vec<String>> for StringSet {
    fn from(values: Vec<String>) -> Self {
        StringSet(values.into_iter().collect())
    }
}

impl StringSet {
    /// Add - adds string to the set.
    pub fn add_entry<Entry: Into<String>>(&mut self, entry: Entry) {
        self.0.insert(entry.into());
    }

    /// Remove - removes string in the set. It does nothing if string does not exist in the set.
    pub fn remove_entries(&mut self, text: &str) {
        self.0.remove(text);
    }

    /// Contains - checks if string is in the set.
    pub fn includes(&self, text: &str) -> bool {
        self.0.contains(text)
    }

    /// FuncMatch - returns new set containing each value who passes match function.
    /// A 'matchFn' should accept element in a set as first argument and
    /// 'matchString' as second argument. The function can do any logic to
    /// compare both the arguments and should return true to accept element in
    /// a set to include in output set else the element is ignored.
    pub fn func_match<F: Fn(&str, &str) -> bool>(&self, match_fn: F, match_string: &str) -> StringSet {
        let mut nset = new_string_set();
        for k in self.0.iter() {
            if match_fn(k, match_string) {
                nset.add_entry(k.clone());
            }
        }
        nset
    }

    /// ApplyFunc - returns new set containing each value processed by 'applyFn'.
    /// A 'applyFn' should accept element in a set as a argument and return
    /// a processed string. The function can do any logic to return a processed
    /// string.
    pub fn apply_func<F: Fn(&str) -> String>(&self, apply_fn: F) -> StringSet {
        let mut nset = new_string_set();
        for k in self.0.iter() {
            nset.add_entry(apply_fn(k));
        }
        nset
    }

    /// Equals - checks whether given set is equal to current set or not.
    pub fn equals<S: AsRef<StringSet>>(&self, sset: S) -> bool {
        self.0 == sset.as_ref().0
    }

    /// Intersection - returns the intersection with given set as new set.
    pub fn intersection<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = new_string_set();
        for k in self.0.iter() {
            if sset.includes(k) {
                nset.add_entry(k.clone());
            }
        }
        nset
    }

    /// Difference - returns the difference with given set as new set.
    pub fn difference<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = new_string_set();
        for k in self.0.iter() {
            if !sset.includes(k) {
                nset.add_entry(k.clone());
            }
        }
        nset
    }

    /// IsEmpty - returns whether the set is empty or not.
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

    /// Union - returns the union with given set as new set.
    pub fn union<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = self.duplicate();
        for k in sset.0.iter() {
            nset.add_entry(k.clone());
        }
        nset
    }

    /// Clone - returns a copy of the set.
    pub fn duplicate(&self) -> StringSet {
        self.clone()
    }

    /// ToSlice - returns StringSet as string slice (sorted).
    pub fn to_slice(&self) -> Vec<String> {
        self.0.iter().cloned().collect()
    }

    /// Len - number of elements.
    pub fn length(&self) -> usize {
        self.0.len()
    }

    /// String - returns printable string of the set.
    pub fn string(&self) -> String {
        format!("{:?}", self.to_slice())
    }

    /// MarshalJSON - converts to JSON data.
    pub fn marshal_json(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.to_slice()).unwrap_or_default())
    }

    /// UnmarshalJSON - parses JSON data and creates new set with it.
    /// If 'data' contains JSON string array, the set contains each string.
    /// If 'data' contains JSON string, the set contains the string as one element.
    /// If 'data' contains Other JSON types, JSON parse error is returned.
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        *self = serde_json::from_slice(data)?;
        Ok(())
    }
}

impl serde::Serialize for StringSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de> serde::Deserialize<'de> for StringSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
            Null(()),
        }
        Ok(match OneOrMany::deserialize(deserializer)? {
            OneOrMany::One(single) => {
                let mut set = new_string_set();
                set.add_entry(single);
                set
            }
            OneOrMany::Many(values) => StringSet(values.into_iter().collect()),
            OneOrMany::Null(_) => new_string_set(),
        })
    }
}

/// NewStringSet - creates new string set.
pub fn new_string_set() -> StringSet {
    StringSet(BTreeSet::new())
}

/// CreateStringSet - creates new string set with given string values.
pub fn create_string_set<I>(sl: I) -> StringSet
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    StringSet(sl.into_iter().map(Into::into).collect())
}

/// CopyStringSet - returns copy of given set.
pub fn copy_string_set(set: &StringSet) -> StringSet {
    set.clone()
}

/// Set is a generic ordered set (set.Set[T]).
pub type Set<T> = BTreeSet<T>;
