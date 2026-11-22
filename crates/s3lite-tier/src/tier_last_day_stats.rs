//! PORT OF go-src/cmd/tier-last-day-stats.go (120 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use chrono::{TimeZone, Timelike, Utc};

// Copyright (c) 2022 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "time"
// "madmin-go/v3"
use s3lite_admin_types as admin_types;



//go:generate msgp -file=$GOFILE -unexported








#[cfg(test)]
pub mod tests;
