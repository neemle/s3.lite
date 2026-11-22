//! PORT OF go-src/cmd/veeam-sos-api.go (218 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "bytes", "context", "encoding/xml", "io", "os", "strings"
// "internal/logger"
use crate::internal::logger;

fn is_zero_int(value: &i32) -> bool {
    *value == 0
}














