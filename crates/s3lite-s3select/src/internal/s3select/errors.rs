//! PORT OF go-src/internal/s3select/errors.go (147 lines)
#![warn(unused_must_use)]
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
    fn underlying_cause(&self) -> Option<&Error>;
    fn error_code(&self) -> String;
    fn error_message(&self) -> String;
    fn http_status_code(&self) -> i32;
    fn error(&self) -> String;
}

/// AsSelectError is `errors.As(err, &serr)` for `var serr SelectError`: Go's per-package `s3Error` types all satisfy the
/// SelectError interface; in Rust they are distinct structs, so every one of them is tried. Returns (code, message, status).
pub fn as_select_error(err: &Error) -> Option<(String, String, i32)> {
    if let Some(error) = s3lite_errkit::find::<_, S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code()));
    }
    if let Some(error) = s3lite_errkit::find::<_, super::sql::S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code()));
    }
    if let Some(error) = s3lite_errkit::find::<_, super::csv::S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code() as i32));
    }
    if let Some(error) = s3lite_errkit::find::<_, super::json::S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code() as i32));
    }
    if let Some(error) = s3lite_errkit::find::<_, super::parquet::S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code() as i32));
    }
    if let Some(error) = s3lite_errkit::find::<_, super::simdj::S3Error>(&err) {
        return Some((error.error_code(), error.error_message(), error.http_status_code() as i32));
    }
    None
}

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

impl SelectError for S3Error {
    fn underlying_cause(&self) -> Option<&Error> {
        self.cause.as_ref()
    }

    fn error_code(&self) -> String {
        self.code.clone()
    }

    fn error_message(&self) -> String {
        self.message.clone()
    }

    fn http_status_code(&self) -> i32 {
        self.status_code
    }

    fn error(&self) -> String {
        self.message.clone()
    }
}

impl std::fmt::Display for S3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for S3Error {}

pub(crate) fn err_malformed_xml(err: Option<Error>) -> S3Error {
    S3Error {
        code: "MalformedXML".to_string(),
        message: "The XML provided was not well-formed or did not validate against our published schema. Check the service documentation and try again: ".to_string()
            + &err.as_ref().map(std::string::ToString::to_string).unwrap_or_default(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_compression_format(err: Option<Error>) -> S3Error {
    S3Error {
        code: "InvalidCompressionFormat".to_string(),
        message: "The file is not in a supported compression format. GZIP, BZIP2, ZSTD, LZ4, S2 and SNAPPY are supported.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_compression(err: Option<Error>, compression_type: CompressionType) -> S3Error {
    S3Error {
        code: "InvalidCompressionFormat".to_string(),
        message: compression_type.0.to_uppercase() + " is not applicable to the queried object. Please correct the request and try again.",
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_data_source(err: Option<Error>) -> S3Error {
    S3Error {
        code: "InvalidDataSource".to_string(),
        message: "Invalid data source type. Only CSV, JSON, and Parquet are supported.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_request_parameter(err: Option<Error>) -> S3Error {
    S3Error {
        code: "InvalidRequestParameter".to_string(),
        message: "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_scan_range_parameter(err: Option<Error>) -> S3Error {
    S3Error {
        code: "InvalidRequestParameter".to_string(),
        message: "The value of a parameter in ScanRange element is invalid. Check the service API documentation and try again.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_object_serialization_conflict(err: Option<Error>) -> S3Error {
    S3Error {
        code: "ObjectSerializationConflict".to_string(),
        message: "InputSerialization specifies more than one format (CSV, JSON, or Parquet), or OutputSerialization specifies more than one format (CSV or JSON). InputSerialization and OutputSerialization can only specify one format each.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_invalid_expression_type(err: Option<Error>) -> S3Error {
    S3Error {
        code: "InvalidExpressionType".to_string(),
        message: "The ExpressionType is invalid. Only SQL expressions are supported.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_missing_required_parameter(err: Option<Error>) -> S3Error {
    S3Error {
        code: "MissingRequiredParameter".to_string(),
        message: "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.".to_string(),
        status_code: 400,
        cause: err,
    }
}

pub(crate) fn err_truncated_input(err: Option<Error>) -> S3Error {
    S3Error {
        code: "TruncatedInput".to_string(),
        message: "Object decompression failed. Check that the object is properly compressed using the format specified in the request.".to_string(),
        status_code: 400,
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
