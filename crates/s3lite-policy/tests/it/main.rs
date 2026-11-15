//! Integration tests of s3lite-policy: public contract only (`s3lite_policy::domain::policy` and its
//! `condition` sub-package).
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
#![allow(clippy::excessive_nesting)]
#![allow(clippy::too_many_lines)] // long test functions are tables of cases
mod actions;
mod bucket_policy;
mod common;
mod condition_funcs;
mod condition_keys;
mod gojson_scanner;
mod go_diff;
mod json_codec;
mod panics;
mod policy_eval;
mod principal_resource;
mod statements;
mod types;
