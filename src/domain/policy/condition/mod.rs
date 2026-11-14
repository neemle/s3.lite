//! condition - IAM policy condition keys, values and functions (github.com/pgsty/silo-pkg/v3/policy/condition).
//!
//! A port of the Go package: the key names, the condition operators with their value validation and evaluation,
//! the JSON (un)marshalling of `Condition` blocks and the policy variable substitution.
use super::*;
use crate::domain::kernel::{set, wildcard};
use crate::prelude::*;
use once_cell::sync::Lazy;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::{Deref, DerefMut};

mod boolnull;
mod datefunc;
mod decode;
mod func;
mod ipfunc;
mod key;
mod keyname;
mod keynames_gen;
mod name;
mod numfunc;
mod stringfunc;
mod timefmt;
mod value;

pub use boolnull::*;
pub use datefunc::*;
pub use func::*;
pub use ipfunc::*;
pub use key::*;
pub use keyname::*;
pub use keynames_gen::*;
pub use name::*;
pub use numfunc::*;
pub use stringfunc::*;
pub use value::*;

pub(super) use decode::functions_from_node;

/// kn - a KeyName constant.
pub(crate) const fn kn(s: &'static str) -> KeyName {
    KeyName(Cow::Borrowed(s))
}
