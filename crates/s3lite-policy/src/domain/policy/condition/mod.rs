//! condition - IAM policy condition keys, values and functions (pkg/policy/condition).
//!
//! A port of the Go package: the key names, the condition operators with their value validation and evaluation,
//! the JSON (un)marshalling of `Condition` blocks and the policy variable substitution.
use std::borrow::Cow;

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

#[cfg(test)]
mod comparison_tests;
#[cfg(test)]
mod ip_tests;
#[cfg(test)]
mod condition_codec_tests;
#[cfg(test)]
mod string_tests;
#[cfg(test)]
mod timefmt_tests;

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
pub(crate) const fn kn(text: &'static str) -> KeyName {
    KeyName(Cow::Borrowed(text))
}
