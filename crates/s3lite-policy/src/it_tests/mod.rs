//! Integration tests of s3lite-policy: public contract only (`crate::domain::policy` and its
//! `condition` sub-package).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
#![expect(clippy::too_many_lines, reason = "long test functions are tables of cases")]
pub(crate) mod actions;
pub(crate) mod bucket_policy;
pub(crate) mod common;
pub(crate) mod condition_funcs;
pub(crate) mod condition_keys;
pub(crate) mod gojson_scanner;
pub(crate) mod go_diff;
pub(crate) mod json_codec;
pub(crate) mod panics;
pub(crate) mod policy_eval;
pub(crate) mod principal_resource;
pub(crate) mod statements;
pub(crate) mod types;
