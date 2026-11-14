//! silo-pkg shim `set` (owner: G5) -- github.com/pgsty/silo-pkg/v3/set
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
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
        write!(f, "{:?}", self.ToSlice())
    }
}
impl fmt::Display for StringSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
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
    fn from(v: Vec<String>) -> Self {
        StringSet(v.into_iter().collect())
    }
}

impl StringSet {
    /// Add - adds string to the set.
    pub fn Add<S: Into<String>>(&mut self, s: S) {
        self.0.insert(s.into());
    }

    /// Remove - removes string in the set. It does nothing if string does not exist in the set.
    pub fn Remove(&mut self, s: &str) {
        self.0.remove(s);
    }

    /// Contains - checks if string is in the set.
    pub fn Contains(&self, s: &str) -> bool {
        self.0.contains(s)
    }

    /// FuncMatch - returns new set containing each value who passes match function.
    /// A 'matchFn' should accept element in a set as first argument and
    /// 'matchString' as second argument. The function can do any logic to
    /// compare both the arguments and should return true to accept element in
    /// a set to include in output set else the element is ignored.
    pub fn FuncMatch<F: Fn(&str, &str) -> bool>(&self, matchFn: F, matchString: &str) -> StringSet {
        let mut nset = NewStringSet();
        for k in self.0.iter() {
            if matchFn(k, matchString) {
                nset.Add(k.clone());
            }
        }
        nset
    }

    /// ApplyFunc - returns new set containing each value processed by 'applyFn'.
    /// A 'applyFn' should accept element in a set as a argument and return
    /// a processed string. The function can do any logic to return a processed
    /// string.
    pub fn ApplyFunc<F: Fn(&str) -> String>(&self, applyFn: F) -> StringSet {
        let mut nset = NewStringSet();
        for k in self.0.iter() {
            nset.Add(applyFn(k));
        }
        nset
    }

    /// Equals - checks whether given set is equal to current set or not.
    pub fn Equals<S: AsRef<StringSet>>(&self, sset: S) -> bool {
        self.0 == sset.as_ref().0
    }

    /// Intersection - returns the intersection with given set as new set.
    pub fn Intersection<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = NewStringSet();
        for k in self.0.iter() {
            if sset.Contains(k) {
                nset.Add(k.clone());
            }
        }
        nset
    }

    /// Difference - returns the difference with given set as new set.
    pub fn Difference<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = NewStringSet();
        for k in self.0.iter() {
            if !sset.Contains(k) {
                nset.Add(k.clone());
            }
        }
        nset
    }

    /// IsEmpty - returns whether the set is empty or not.
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }

    /// Union - returns the union with given set as new set.
    pub fn Union<S: AsRef<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.as_ref();
        let mut nset = self.Clone();
        for k in sset.0.iter() {
            nset.Add(k.clone());
        }
        nset
    }

    /// Clone - returns a copy of the set.
    pub fn Clone(&self) -> StringSet {
        self.clone()
    }

    /// ToSlice - returns StringSet as string slice (sorted).
    pub fn ToSlice(&self) -> Vec<String> {
        self.0.iter().cloned().collect()
    }

    /// Len - number of elements.
    pub fn Len(&self) -> usize {
        self.0.len()
    }

    /// String - returns printable string of the set.
    pub fn String(&self) -> String {
        format!("{:?}", self.ToSlice())
    }

    /// MarshalJSON - converts to JSON data.
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&self.ToSlice())?)
    }

    /// UnmarshalJSON - parses JSON data and creates new set with it.
    /// If 'data' contains JSON string array, the set contains each string.
    /// If 'data' contains JSON string, the set contains the string as one element.
    /// If 'data' contains Other JSON types, JSON parse error is returned.
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        *self = serde_json::from_slice(data)?;
        Ok(())
    }
}

impl serde::Serialize for StringSet {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_seq(self.0.iter())
    }
}

impl<'de> serde::Deserialize<'de> for StringSet {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
            Null(()),
        }
        Ok(match OneOrMany::deserialize(d)? {
            OneOrMany::One(s) => {
                let mut set = NewStringSet();
                set.Add(s);
                set
            }
            OneOrMany::Many(v) => StringSet(v.into_iter().collect()),
            OneOrMany::Null(_) => NewStringSet(),
        })
    }
}

/// NewStringSet - creates new string set.
pub fn NewStringSet() -> StringSet {
    StringSet(BTreeSet::new())
}

/// CreateStringSet - creates new string set with given string values.
pub fn CreateStringSet<I>(sl: I) -> StringSet
where
    I: IntoIterator,
    I::Item: Into<String>,
{
    StringSet(sl.into_iter().map(Into::into).collect())
}

/// CopyStringSet - returns copy of given set.
pub fn CopyStringSet(set: &StringSet) -> StringSet {
    set.clone()
}

/// Set is a generic ordered set (set.Set[T]).
pub type Set<T> = BTreeSet<T>;
