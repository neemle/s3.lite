//! pkg shim `policy` (owner: G5) -- pkg/policy (+ policy/condition)
//!
//! IAM policy engine: Policy / Statement / Args, bucket policies (BucketPolicy / BPStatement / Principal),
//! Action / AdminAction / KMSAction sets, Resource sets and the `condition` sub-package (keys, values,
//! condition functions).
//!
//! This is a port of the package (pkg v3.16.1), checked against the reference code by the differential test
//! `tests/it/reference_diff.rs` (cases and the reference results in `tests/fixtures/reference_policy`). The name tables
//! (`tables.rs`, `constants_gen.rs`, `condition/keynames_gen.rs`) were generated from the reference constants once and are
//! plain source.
//!
//! Notes:
//!  * Action-like string types (`Action`, `AdminAction`, ...) are `Copy` newtypes over `&'static str`
//!    (so they can be `const` and used in `match` patterns); strings parsed at run time are interned (leaked).
//!  * `KMSAction` is an alias of `AdminAction` (the reference consts are untyped and used as both).
//!  * The reference sets are unordered maps; here they are ordered sets, so wherever the reference's message depends on
//!    map iteration order (the first of several invalid actions, ...) one of the possible the reference messages is
//!    produced.
//!  * The reference decodes JSON with `encoding/json`; `wire_json.rs` and `decode.rs` reproduce its decode semantics and
//!    error texts for the policy types. Not reproduced: a repeated "Statement" key merging into the previous array.
#![warn(unused_must_use)]
#[macro_use]
mod types;
mod action;
mod actionset;
mod bucket_policy;
pub mod condition;
mod constants_gen;
mod decode;
mod encode;
mod wire_json;
mod policy;
mod principal;
mod resource;
mod statement;
mod tables;
pub use action::*;
pub use actionset::*;
pub use bucket_policy::*;
pub use wire_json::*;
pub use policy::*;
pub use principal::*;
pub use resource::*;
pub use statement::*;
pub use tables::*;
pub use types::*;
// explicit: shadows the prelude's `Error` alias
pub use types::Error;

#[cfg(test)]
mod action_tests;
#[cfg(test)]
mod resource_tests;
#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod bucket_policy_tests;
