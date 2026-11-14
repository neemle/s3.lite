//! PORT OF go-src/internal/s3select/sql/errors.go (110 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

#[derive(Debug)]
pub struct s3Error {
    pub code: String,
    pub message: String,
    pub statusCode: i32,
    pub cause: Option<Error>,
}

impl s3Error {
    pub fn Cause(&self) -> Option<&Error> {
        self.cause.as_ref()
    }

    pub fn ErrorCode(&self) -> String {
        self.code.clone()
    }

    pub fn ErrorMessage(&self) -> String {
        self.message.clone()
    }

    pub fn HTTPStatusCode(&self) -> i32 {
        self.statusCode
    }

    pub fn Error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for s3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for s3Error {}

pub fn errInvalidDataType(err: Error) -> s3Error {
    s3Error {
        code: "InvalidDataType".to_string(),
        message: "The SQL expression contains an invalid data type.".to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errIncorrectSQLFunctionArgumentType(err: Error) -> s3Error {
    s3Error {
        code: "IncorrectSqlFunctionArgumentType".to_string(),
        message: "Incorrect type of arguments in function call.".to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errLikeInvalidInputs(err: Error) -> s3Error {
    s3Error {
        code: "LikeInvalidInputs".to_string(),
        message: "Invalid argument given to the LIKE clause in the SQL expression.".to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errQueryParseFailure(err: Error) -> s3Error {
    s3Error {
        code: "ParseSelectFailure".to_string(),
        message: err.to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errQueryAnalysisFailure(err: Error) -> s3Error {
    s3Error {
        code: "InvalidQuery".to_string(),
        message: err.to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errBadTableName(err: Error) -> s3Error {
    s3Error {
        code: "BadTableName".to_string(),
        message: format!("The table name is not supported: {}", err),
        statusCode: 400,
        cause: Some(err),
    }
}

pub fn errDataSource(err: Error) -> s3Error {
    s3Error {
        code: "DataSourcePathUnsupported".to_string(),
        message: format!("Data source: {}", err),
        statusCode: 400,
        cause: Some(err),
    }
}
