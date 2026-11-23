//! PORT OF go-src/internal/s3select/sql/errors.go (110 lines)
#![warn(unused_must_use)]
use crate::prelude::Error;
use base64::Engine as _;
use crate::internal::s3select::S3Error;

pub(crate) fn err_invalid_data_type(err: Error) -> S3Error {
    S3Error::new("InvalidDataType", "The SQL expression contains an invalid data type.", Some(err))
}

pub(crate) fn err_incorrect_sql_function_argument_type(err: Error) -> S3Error {
    S3Error::new("IncorrectSqlFunctionArgumentType", "Incorrect type of arguments in function call.", Some(err))
}

pub(crate) fn err_like_invalid_inputs(err: Error) -> S3Error {
    S3Error::new("LikeInvalidInputs", "Invalid argument given to the LIKE clause in the SQL expression.", Some(err))
}

pub(crate) fn err_query_parse_failure(err: Error) -> S3Error {
    S3Error::new("ParseSelectFailure", err.to_string(), Some(err))
}

pub(crate) fn err_query_analysis_failure(err: Error) -> S3Error {
    S3Error::new("InvalidQuery", err.to_string(), Some(err))
}

pub(crate) fn err_bad_table_name(err: Error) -> S3Error {
    S3Error::new("BadTableName", format!("The table name is not supported: {err}"), Some(err))
}

pub(crate) fn err_data_source(err: Error) -> S3Error {
    S3Error::new("DataSourcePathUnsupported", format!("Data source: {err}"), Some(err))
}
