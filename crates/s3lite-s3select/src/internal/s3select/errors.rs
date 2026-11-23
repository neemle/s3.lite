//! PORT OF go-src/internal/s3select/errors.go (147 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::message;
use crate::internal::s3select::select::CompressionType;
use base64::Engine as _;
use serde::de::Error as _;
use crate::prelude::Error;
use std::sync::Arc;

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

/// The HTTP status every select error is answered with.
pub(crate) const SELECT_ERROR_STATUS: i32 = 400;

/// An error of a select request the client is told about as an S3 error: the code, the message and what caused it
/// (<https://docs.aws.amazon.com/AmazonS3/latest/API/RESTObjectSELECTContent.html#RESTObjectSELECTContent-responses-special-errors>).
#[derive(Debug, Clone)]
pub(crate) struct S3Error {
    code: &'static str,
    message: String,
    cause: Option<Arc<Error>>,
}

impl S3Error {
    pub(crate) fn new(code: &'static str, message: impl Into<String>, cause: Option<Error>) -> S3Error {
        S3Error { code, message: message.into(), cause: cause.map(Arc::new) }
    }
}

impl std::fmt::Display for S3Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

impl std::error::Error for S3Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_ref().map(|cause| -> &(dyn std::error::Error + 'static) { &***cause })
    }
}

/// AsSelectError is `errors.As(err, &serr)` for `var serr SelectError`: the (code, message, HTTP status) of the select
/// error an error is or carries.
pub fn as_select_error(err: &Error) -> Option<(String, String, i32)> {
    let error = s3lite_errkit::find::<_, S3Error>(err)?;
    Some((error.code.to_string(), error.message.clone(), SELECT_ERROR_STATUS))
}

pub(crate) fn err_malformed_xml(err: Option<Error>) -> S3Error {
    S3Error::new("MalformedXML", "The XML provided was not well-formed or did not validate against our published schema. Check the service documentation and try again: ".to_string()
            + &err.as_ref().map(std::string::ToString::to_string).unwrap_or_default(), err)
}

pub(crate) fn err_invalid_compression_format(err: Option<Error>) -> S3Error {
    S3Error::new("InvalidCompressionFormat", "The file is not in a supported compression format. GZIP, BZIP2, ZSTD, LZ4, S2 and SNAPPY are supported.", err)
}

pub(crate) fn err_invalid_compression(err: Option<Error>, compression_type: CompressionType) -> S3Error {
    S3Error::new("InvalidCompressionFormat", compression_type.name().to_string() + " is not applicable to the queried object. Please correct the request and try again.", err)
}

pub(crate) fn err_invalid_data_source(err: Option<Error>) -> S3Error {
    S3Error::new("InvalidDataSource", "Invalid data source type. Only CSV, JSON, and Parquet are supported.", err)
}

pub(crate) fn err_invalid_request_parameter(err: Option<Error>) -> S3Error {
    S3Error::new("InvalidRequestParameter", "The value of a parameter in SelectRequest element is invalid. Check the service API documentation and try again.", err)
}

pub(crate) fn err_invalid_scan_range_parameter(err: Option<Error>) -> S3Error {
    S3Error::new("InvalidRequestParameter", "The value of a parameter in ScanRange element is invalid. Check the service API documentation and try again.", err)
}

pub(crate) fn err_object_serialization_conflict(err: Option<Error>) -> S3Error {
    S3Error::new("ObjectSerializationConflict", "InputSerialization specifies more than one format (CSV, JSON, or Parquet), or OutputSerialization specifies more than one format (CSV or JSON). InputSerialization and OutputSerialization can only specify one format each.", err)
}

pub(crate) fn err_invalid_expression_type(err: Option<Error>) -> S3Error {
    S3Error::new("InvalidExpressionType", "The ExpressionType is invalid. Only SQL expressions are supported.", err)
}

pub(crate) fn err_missing_required_parameter(err: Option<Error>) -> S3Error {
    S3Error::new("MissingRequiredParameter", "The SelectRequest entity is missing a required parameter. Check the service documentation and try again.", err)
}

pub(crate) fn err_truncated_input(err: Option<Error>) -> S3Error {
    S3Error::new("TruncatedInput", "Object decompression failed. Check that the object is properly compressed using the format specified in the request.", err)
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
