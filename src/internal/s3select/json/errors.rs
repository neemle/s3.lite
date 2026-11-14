//! PORT OF go-src/internal/s3select/json/errors.go (76 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// errLineTooLong = errors.New("line exceeds maximum allowed length")
pub fn errLineTooLong() -> Error {
    anyhow!("line exceeds maximum allowed length")
}

#[derive(Debug, Clone)]
pub struct s3Error {
    pub code: String,
    pub message: String,
    pub statusCode: isize,
    pub cause: Option<std::sync::Arc<Error>>,
}

impl s3Error {
    pub fn Cause(&self) -> Option<&Error> {
        self.cause.as_deref()
    }

    pub fn ErrorCode(&self) -> String {
        self.code.clone()
    }

    pub fn ErrorMessage(&self) -> String {
        self.message.clone()
    }

    pub fn HTTPStatusCode(&self) -> isize {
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

pub fn errInvalidJSONType(err: Error) -> s3Error {
    s3Error {
        code: "InvalidJsonType".to_string(),
        message: "The JsonType is invalid. Only DOCUMENT and LINES are supported.".to_string(),
        statusCode: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}

pub fn errJSONParsingError(err: Error) -> s3Error {
    s3Error {
        code: "JSONParsingError".to_string(),
        message: "Encountered an error parsing the JSON file. Check the file and try again.".to_string(),
        statusCode: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}

pub fn errOverMaxRecordSize(err: Error) -> s3Error {
    s3Error {
        code: "OverMaxRecordSize".to_string(),
        message: "The length of a record in the input or result is greater than maxCharsPerRecord of 1 MB.".to_string(),
        statusCode: 400,
        cause: Some(std::sync::Arc::new(err)),
    }
}
