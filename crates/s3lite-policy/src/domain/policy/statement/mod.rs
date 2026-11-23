//! Statement: evaluation and validation of one IAM policy statement (statement.go).

mod statement;
mod constants;
mod statement_functions;

pub use statement::Statement;

use constants::{LEGACY_BUCKET_RESOURCE_MATCH};
use statement_functions::{action_kind, build_resource};
