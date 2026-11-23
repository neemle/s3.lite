use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::collections::BTreeSet;
use crate::pkg::set::string_create::new_string_set;
use crate::pkg::set::string_set_visitor::StringSetVisitor;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringSet(pub BTreeSet<String>);

impl std::ops::Deref for StringSet {
    type Target = BTreeSet<String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for StringSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl StringSet {
/// Add - adds string to the set.
    pub fn add_entry<S: Into<String>>(&mut self, element: S) {
        self.0.insert(element.into());
    }

/// Remove - removes string in the set. It does nothing if string does not exist in the set.
    pub fn remove_entries<S: AsRef<str>>(&mut self, element: S) {
        self.0.remove(element.as_ref());
    }

/// Contains - checks if string is in the set.
    pub fn includes<S: AsRef<str>>(&self, element: S) -> bool {
        self.0.contains(element.as_ref())
    }

/// IsEmpty - checks whether the set is empty or not.
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

/// Len - number of elements (Go: len(set)).
    pub fn length(&self) -> usize {
        self.0.len()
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
    /// A 'applyFn' should accept element in a set as an argument and return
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
    pub fn equals<S: Borrow<StringSet>>(&self, sset: S) -> bool {
        self.0 == sset.borrow().0
    }

/// Intersection - returns the intersection with given set as new set.
    pub fn intersection<S: Borrow<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.borrow();
        let mut nset = new_string_set();
        for k in self.0.iter() {
            if sset.0.contains(k) {
                nset.add_entry(k.clone());
            }
        }
        nset
    }

/// Difference - returns the difference with given set as new set.
    pub fn difference<S: Borrow<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.borrow();
        let mut nset = new_string_set();
        for k in self.0.iter() {
            if !sset.0.contains(k) {
                nset.add_entry(k.clone());
            }
        }
        nset
    }

/// Union - returns the union with given set as new set.
    pub fn union<S: Borrow<StringSet>>(&self, sset: S) -> StringSet {
        let sset = sset.borrow();
        let mut nset = self.clone();
        for k in sset.0.iter() {
            nset.add_entry(k.clone());
        }
        nset
    }

/// ToSlice - returns StringSet as string slice (sorted).
    pub fn to_slice(&self) -> Vec<String> {
        self.0.iter().cloned().collect()
    }
}

impl Serialize for StringSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de> Deserialize<'de> for StringSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(StringSetVisitor)
    }
}
