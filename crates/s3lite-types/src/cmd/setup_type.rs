//! PORT OF go-src/cmd/setup-type.go (53 lines)
#![warn(unused_must_use)]
use crate::cmd::httprange::HTTPRangeSpecMethods;
use crate::cmd::setup_type::SetupType::{
    DistErasureSetupType, ErasureSDSetupType, ErasureSetupType, FSSetupType, UnknownSetupType,
};
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

// The server modes (moved from `cmd::globals`, which re-exports them): the text a `SetupType` prints as.
pub const GLOBAL_SRV_MODE_FS: &str = "mode-server-fs";
pub const GLOBAL_SRV_MODE_ERASURE_SD: &str = "mode-server-xl-single";
pub const GLOBAL_SRV_MODE_ERASURE: &str = "mode-server-xl";
pub const GLOBAL_SRV_MODE_DIST_ERASURE: &str = "mode-server-distributed-xl";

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

// SetupType - enum for setup type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(i64)]
pub enum SetupType {
    // UnknownSetupType - starts with unknown setup type.
    #[default]
    UnknownSetupType = 0,

    // FSSetupType - FS setup type enum.
    FSSetupType,

    // ErasureSDSetupType - Erasure single drive setup enum.
    ErasureSDSetupType,

    // ErasureSetupType - Erasure setup type enum.
    ErasureSetupType,

    // DistErasureSetupType - Distributed Erasure setup type enum.
    DistErasureSetupType,
}
pub use SetupType::*;

impl SetupType {
    pub fn string(&self) -> String {
        match self {
            SetupType::FSSetupType => return GLOBAL_SRV_MODE_FS.to_string(),
            SetupType::ErasureSDSetupType => return GLOBAL_SRV_MODE_ERASURE_SD.to_string(),
            SetupType::ErasureSetupType => return GLOBAL_SRV_MODE_ERASURE.to_string(),
            SetupType::DistErasureSetupType => return GLOBAL_SRV_MODE_DIST_ERASURE.to_string(),
            _ => {}
        }

        "unknown".to_string()
    }
}

impl std::fmt::Display for SetupType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
