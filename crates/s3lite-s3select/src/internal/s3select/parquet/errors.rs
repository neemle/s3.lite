//! PORT OF go-src/internal/s3select/parquet/errors.go (54 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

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

pub(crate) fn err_parquet_parsing_error(err: Error) -> S3Error {
    S3Error {
        code: "ParquetParsingError".to_string(),
        message: "Error parsing Parquet file. Please check the file and try again.".to_string(),
        status_code: 400,
        cause: Some(err),
    }
}
