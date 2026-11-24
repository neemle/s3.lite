//! Statement: evaluation and validation of one IAM policy statement (statement.go).

mod statement;
mod constants;
mod statement_functions;

pub use statement::Statement;


#[cfg(test)]
mod statement_functions_tests;
