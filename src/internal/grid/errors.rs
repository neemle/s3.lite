//! PORT OF go-src/internal/grid/errors.go (43 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2023 MinIO, Inc.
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

use std::sync::LazyLock;

// Sentinel errors: compare with `.to_string()` (see PORTING.md).

// ErrUnknownHandler is returned when an unknown handler is requested.
pub static ErrUnknownHandler: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("unknown mux handler");

// ErrHandlerAlreadyExists is returned when a handler is already registered.
pub static ErrHandlerAlreadyExists: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("mux handler already exists");

// ErrIncorrectSequence is returned when an out-of-sequence item is received.
pub static ErrIncorrectSequence: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("out-of-sequence item received");

// ErrResponse is a remote error response.
#[derive(Clone, Debug, Default)]
pub struct ErrResponse {
    pub msg: String,
}

impl ErrResponse {
    pub fn Error(&self) -> String {
        format!("remote: {}", self.msg)
    }
}

impl std::fmt::Display for ErrResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.Error())
    }
}

impl std::error::Error for ErrResponse {}
