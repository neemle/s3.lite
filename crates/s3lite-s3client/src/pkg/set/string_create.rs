use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::collections::BTreeSet;
use crate::pkg::set::string_set::StringSet;

/// NewStringSet - creates new string set.
pub fn new_string_set() -> StringSet {
    StringSet(BTreeSet::new())
}

/// CreateStringSet - creates new string set with given string values.
pub fn create_string_set<I>(items: I) -> StringSet
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    StringSet(items.into_iter().map(|item| item.as_ref().to_string()).collect())
}
