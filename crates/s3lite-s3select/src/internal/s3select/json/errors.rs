//! PORT OF go-src/internal/s3select/json/errors.go (76 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// errLineTooLong = errors.New("line exceeds maximum allowed length")
pub(crate) fn err_line_too_long() -> Error {
    anyhow!("line exceeds maximum allowed length")
}

#[derive(Debug, Clone)]
pub struct S3Error {
    pub code: String,
    pub message: String,
    pub status_code: isize,
    pub cause: Option<std::sync::Arc<Error>>,
}

impl S3Error {
    pub fn underlying_cause(&self) -> Option<&Error> {
        self.cause.as_deref()
    }

    pub fn error_code(&self) -> String {
        self.code.clone()
    }

    pub fn error_message(&self) -> String {
        self.message.clone()
    }

    pub fn http_status_code(&self) -> isize {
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

pub(crate) fn err_invalid_json_type(err: Error) -> S3Error {
    S3Error {
        code: "InvalidJsonType".to_string(),
        message: "The JsonType is invalid. Only DOCUMENT and LINES are supported.".to_string(),
        status_code: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}

pub(crate) fn err_json_parsing_error(err: Error) -> S3Error {
    S3Error {
        code: "JSONParsingError".to_string(),
        message: "Encountered an error parsing the JSON file. Check the file and try again.".to_string(),
        status_code: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}

pub(crate) fn err_over_max_record_size(err: Error) -> S3Error {
    S3Error {
        code: "OverMaxRecordSize".to_string(),
        message: "The length of a record in the input or result is greater than maxCharsPerRecord of 1 MB.".to_string(),
        status_code: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}
