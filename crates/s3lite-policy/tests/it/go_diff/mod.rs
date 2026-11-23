//! Differential test of the IAM / bucket policy engine against the real Go code (DOS-83).
//!
//! tests/fixtures/go_policy/cases.jsonl(.zst) is a stream of test cases (policies, requests, patterns, ...), and
//! expected.jsonl(.zst) the result the Go engine (pkg/policy, built by
//! scripts/go_policy/regen.sh) produced for the same line. This test feeds every case to the Rust engine and requires
//! identical results: validation / parse error texts, evaluation decisions, JSON encoding, constant tables.
//!
//! Go map iteration is random, so the Go side records every distinct outcome ("alts") of an operation whose result
//! can depend on it; the Rust result must be one of them.
//! POLICY_DIFF_REPORT=<file> writes every mismatch to a file, POLICY_DIFF_SHOW=<n> prints n of them (default 25).

mod args_canon;
mod op_static;
mod policy_engine;
mod res;

use args_canon::{bp_args_of, check_decisions, check_marshal, cond_map, expect_one_of, fixture, guard, op_merge, op_policy, outcome, string_field, strings};
use op_static::{run_case};
use res::{Res};
