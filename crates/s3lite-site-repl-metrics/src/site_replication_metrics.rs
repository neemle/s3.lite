//! PORT OF go-src/cmd/site-replication-metrics.go (288 lines)
#![warn(unused_must_use)]
#[cfg(test)]
use anyhow::anyhow;
#[cfg(test)]
use s3lite_ports::ports::storage::StorageAPI;
#[cfg(test)]
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataRegistry, cfg};
#[cfg(test)]
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, SiteReplicationDiagnostics};
#[cfg(test)]
use s3lite_service_core::cmd::replication_types::{EpHealth, ReplStat};
#[cfg(test)]
use s3lite_service_core::cmd::site_replication_types::SRStats;
#[cfg(test)]
use s3lite_types::cmd::{LARGE, SMALL, TOTAL, endpoint};
#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;
#[cfg(test)]
use base64::Engine as _;
#[cfg(test)]
use s3lite_erasure::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_erasure::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_erasure::prelude::Store as _;
#[cfg(test)]
use s3lite_erasure::prelude::Type as _;
#[cfg(test)]
use s3lite_metacache::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_metacache::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_metacache::prelude::Store as _;
#[cfg(test)]
use s3lite_metacache::prelude::Type as _;
#[cfg(test)]
use s3lite_ports::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_ports::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_ports::prelude::Store as _;
#[cfg(test)]
use s3lite_ports::prelude::Type as _;
#[cfg(test)]
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_service_core::cmd::Type as _;
#[cfg(test)]
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_service_core::prelude::Store as _;
#[cfg(test)]
use s3lite_service_core::prelude::Type as _;
#[cfg(test)]
use s3lite_types::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_types::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_types::prelude::Store as _;
#[cfg(test)]
use s3lite_types::prelude::Type as _;
#[cfg(test)]
use s3lite_xl_storage::prelude::ReaderPtr as _;
#[cfg(test)]
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
#[cfg(test)]
use s3lite_xl_storage::prelude::Store as _;
#[cfg(test)]
use s3lite_xl_storage::prelude::Type as _;

#[cfg(test)]
use std::sync::atomic::AtomicI64;
#[cfg(test)]
use parking_lot::RwLock as PLRwLock;

pub use s3lite_types::reloc::replication::{RStat, RTimedMetrics};

// Copyright (c) 2015-2022 MinIO, Inc.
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

//go:generate msgp -file $GOFILE

#[cfg(test)]
mod tests;
