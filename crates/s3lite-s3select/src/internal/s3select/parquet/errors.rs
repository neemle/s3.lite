//! PORT OF go-src/internal/s3select/parquet/errors.go (54 lines)
#![warn(unused_must_use)]
use crate::prelude::Error;
use base64::Engine as _;
use crate::internal::s3select::S3Error;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

pub(crate) fn err_parquet_parsing_error(err: Error) -> S3Error {
    S3Error::new("ParquetParsingError", "Error parsing Parquet file. Please check the file and try again.", Some(err))
}
