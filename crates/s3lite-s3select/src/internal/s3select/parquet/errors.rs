//! PORT OF go-src/internal/s3select/parquet/errors.go (54 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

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

pub fn errParquetParsingError(err: Error) -> s3Error {
    s3Error {
        code: "ParquetParsingError".to_string(),
        message: "Error parsing Parquet file. Please check the file and try again.".to_string(),
        statusCode: 400,
        cause: Some(err),
    }
}
