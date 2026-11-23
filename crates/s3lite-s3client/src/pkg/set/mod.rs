//! s3client/pkg/set -- StringSet.
//!
//! Go's `StringSet` is `map[string]struct{}`; here it is a newtype over `BTreeSet<String>` (so `ToSlice()`
//! is naturally sorted, like the Go implementation). `Deref`s to the BTreeSet so `len()`, `iter()`, ... work.
//! `CreateStringSet` takes anything that iterates over string-like items (`Vec<String>`, `&Vec<String>`, `&[&str]`, ...).

#![warn(unused_must_use)]

mod string_set;
mod string_create;
mod string_set_visitor;

pub use string_set::StringSet;
pub use string_create::{create_string_set, new_string_set};

use string_set_visitor::{StringSetVisitor};
