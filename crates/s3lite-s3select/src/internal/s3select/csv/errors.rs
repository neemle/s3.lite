//! PORT OF go-src/internal/s3select/csv/errors.go (76 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Error;
use base64::Engine as _;
use crate::internal::s3select::S3Error;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// errLineTooLong = errors.New("line exceeds maximum allowed length")
pub(crate) fn err_line_too_long() -> Error {
    anyhow!("line exceeds maximum allowed length")
}

pub(crate) fn err_csv_parsing_error(err: Error) -> S3Error {
    S3Error::new("CSVParsingError", "Encountered an error parsing the CSV file. Check the file and try again.", Some(err))
}

pub(crate) fn err_over_max_record_size(err: Error) -> S3Error {
    S3Error::new("OverMaxRecordSize", "The length of a record in the input or result is greater than maxCharsPerRecord of 1 MB.", Some(err))
}

pub(crate) fn err_invalid_text_encoding_error() -> S3Error {
    S3Error::new("InvalidTextEncoding", "UTF-8 encoding is required.", Some(anyhow!("invalid utf8 encoding")))
}
