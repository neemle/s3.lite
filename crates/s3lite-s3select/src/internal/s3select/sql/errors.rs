//! PORT OF go-src/internal/s3select/sql/errors.go (110 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

#[derive(Debug)]
pub struct S3Error {
    pub code: String,
    pub message: String,
    pub status_code: i32,
    pub cause: Option<Error>,
}

impl S3Error {
    pub fn underlying_cause(&self) -> Option<&Error> {
        self.cause.as_ref()
    }

    pub fn error_code(&self) -> String {
        self.code.clone()
    }

    pub fn error_message(&self) -> String {
        self.message.clone()
    }

    pub fn http_status_code(&self) -> i32 {
        self.status_code
    }

    pub fn error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for S3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for S3Error {}

pub(crate) fn err_invalid_data_type(err: Error) -> S3Error {
    S3Error {
        code: "InvalidDataType".to_string(),
        message: "The SQL expression contains an invalid data type.".to_string(),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_incorrect_sql_function_argument_type(err: Error) -> S3Error {
    S3Error {
        code: "IncorrectSqlFunctionArgumentType".to_string(),
        message: "Incorrect type of arguments in function call.".to_string(),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_like_invalid_inputs(err: Error) -> S3Error {
    S3Error {
        code: "LikeInvalidInputs".to_string(),
        message: "Invalid argument given to the LIKE clause in the SQL expression.".to_string(),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_query_parse_failure(err: Error) -> S3Error {
    S3Error {
        code: "ParseSelectFailure".to_string(),
        message: err.to_string(),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_query_analysis_failure(err: Error) -> S3Error {
    S3Error {
        code: "InvalidQuery".to_string(),
        message: err.to_string(),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_bad_table_name(err: Error) -> S3Error {
    S3Error {
        code: "BadTableName".to_string(),
        message: format!("The table name is not supported: {err}"),
        status_code: 400,
        cause: Some(err),
    }
}

pub(crate) fn err_data_source(err: Error) -> S3Error {
    S3Error {
        code: "DataSourcePathUnsupported".to_string(),
        message: format!("Data source: {err}"),
        status_code: 400,
        cause: Some(err),
    }
}
