//! Integration tests of s3lite-policy: public contract only (`s3lite_policy::domain::policy` and its
//! `condition` sub-package).
#![expect(
    clippy::cognitive_complexity,
    reason = "assertion tables: every assert! macro counts as a branch"
)]
#![expect(clippy::too_many_lines, reason = "long test functions are tables of cases")]
mod actions;
mod bucket_policy;
mod common;
mod condition_funcs;
mod condition_keys;
mod wire_json_scanner;
mod reference_diff;
mod json_codec;
mod panics;
mod policy_eval;
mod principal_resource;
mod statements;
mod types;
