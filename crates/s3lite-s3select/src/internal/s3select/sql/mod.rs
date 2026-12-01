//! Go package `internal/s3select/sql`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod aggregation;
pub(crate) use aggregation::*;
mod analysis;
mod errors;
mod evaluate;
mod funceval;
mod jsonpath;
mod parser;
pub(crate) use parser::*;
mod record;
pub(crate) use record::*;
mod statement;
pub(crate) use statement::*;
mod stringfuncs;
mod timestamp_text;
pub(crate) use timestamp_text::*;
mod timestampfuncs;
mod utils;
mod value;
pub(crate) use value::*;
mod value_contrib;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod statement_tests;
#[cfg(test)]
mod value_tests;
