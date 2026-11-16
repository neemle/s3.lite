//! PORT OF go-src/internal/s3select/errors.go (147 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// SelectError - represents s3 select error specified in
// https://docs.aws.amazon.com/AmazonS3/latest/API/RESTObjectSELECTContent.html#RESTObjectSELECTContent-responses-special-errors.
pub trait SelectError {
    fn Cause(&self) -> Option<&Error>;
    fn ErrorCode(&self) -> String;
    fn ErrorMessage(&self) -> String;
    fn HTTPStatusCode(&self) -> i32;
    fn Error(&self) -> String;
}

/// AsSelectError is `errors.As(err, &serr)` for `var serr SelectError`: Go's per-package `s3Error` types all satisfy the
/// SelectError interface; in Rust they are distinct structs, so every one of them is tried. Returns (code, message, status).
pub fn AsSelectError(err: &Error) -> Option<(String, String, i32)> {
    if let Some(e) = s3lite_errkit::find::<_, s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode()));
    }
    if let Some(e) = s3lite_errkit::find::<_, super::sql::s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode()));
    }
    if let Some(e) = s3lite_errkit::find::<_, super::csv::s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode() as i32));
    }
    if let Some(e) = s3lite_errkit::find::<_, super::json::s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode() as i32));
    }
    if let Some(e) = s3lite_errkit::find::<_, super::parquet::s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode() as i32));
    }
    if let Some(e) = s3lite_errkit::find::<_, super::simdj::s3Error>(&err) {
        return Some((e.ErrorCode(), e.ErrorMessage(), e.HTTPStatusCode() as i32));
    }
    None
}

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

impl SelectError for s3Error {
    fn Cause(&self) -> Option<&Error> {
        self.cause.as_ref()
    }

    fn ErrorCode(&self) -> String {
        self.code.clone()
    }

    fn ErrorMessage(&self) -> String {
        self.message.clone()
    }

    fn HTTPStatusCode(&self) -> i32 {
        self.statusCode
    }

    fn Error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for s3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for s3Error {}

pub fn errMalformedXML(err: Option<Error>) -> s3Error {
    s3Error {
        code: "MalformedXML".to_string(),
        message: "The XML provided was not well-formed or did not validate against our published schema. Check the service documentation and try again: ".to_string()
            + &err.as_ref().map(|e| e.to_string()).unwrap_or_default(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidCompressionFormat(err: Option<Error>) -> s3Error {
    s3Error {
        code: "InvalidCompressionFormat".to_string(),
        message: "The file is not in a supported compression format. GZIP, BZIP2, ZSTD, LZ4, S2 and SNAPPY are supported.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidCompression(err: Option<Error>, t: CompressionType) -> s3Error {
    s3Error {
        code: "InvalidCompressionFormat".to_string(),
        message: t.0.to_uppercase() + " is not applicable to the queried object. Please correct the request and try again.",
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidDataSource(err: Option<Error>) -> s3Error {
    s3Error {
        code: "InvalidDataSource".to_string(),
        message: "Invalid data source type. Only CSV, JSON, and Parquet are supported.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidRequestParameter(err: Option<Error>) -> s3Error {
    s3Error {
        code: "InvalidRequestParameter".to_string(),
        message: "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidScanRangeParameter(err: Option<Error>) -> s3Error {
    s3Error {
        code: "InvalidRequestParameter".to_string(),
        message: "The value of a parameter in ScanRange element is invalid. Check the service API documentation and try again.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errObjectSerializationConflict(err: Option<Error>) -> s3Error {
    s3Error {
        code: "ObjectSerializationConflict".to_string(),
        message: "InputSerialization specifies more than one format (CSV, JSON, or Parquet), or OutputSerialization specifies more than one format (CSV or JSON). InputSerialization and OutputSerialization can only specify one format each.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errInvalidExpressionType(err: Option<Error>) -> s3Error {
    s3Error {
        code: "InvalidExpressionType".to_string(),
        message: "The ExpressionType is invalid. Only SQL expressions are supported.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errMissingRequiredParameter(err: Option<Error>) -> s3Error {
    s3Error {
        code: "MissingRequiredParameter".to_string(),
        message: "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

pub fn errTruncatedInput(err: Option<Error>) -> s3Error {
    s3Error {
        code: "TruncatedInput".to_string(),
        message: "Object decompression failed. Check that the object is properly compressed using the format specified in the request.".to_string(),
        statusCode: 400,
        cause: err,
    }
}

/// A Go runtime panic (index out of range, ...) raised while a select request runs. The Go server recovers it in its
/// generic handler and answers 500 InternalError; a response stream that was not started yet is replaced by that error.
#[derive(Debug)]
pub struct GoPanic(pub String);

impl std::fmt::Display for GoPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for GoPanic {}
