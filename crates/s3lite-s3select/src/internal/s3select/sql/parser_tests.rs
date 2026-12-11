//! The SQL parser against the REAL `sql.ParseSelectStatement` (participle v0.7.1 grammar plus analysis, 2791 valid,
//! malformed and mutated queries run, tests/fixtures/reference_sqlparse/gen/ -> cases.json): the same verdict,
//! the same S3 error code and the same error message for every one of them; and malformed queries never panic.
use super::*;
use crate::internal::s3select::as_select_error;
use s3lite_testkit::catch_panic;

mod sql_parser_reference;
mod sql_evaluation;
mod sql_aggregates_and_paths;
use sql_evaluation::{evaluate_in_memory};
