//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/site-replication-metrics_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
#[cfg(test)]
use anyhow::anyhow;
#[cfg(test)]
use s3lite_iam::IamStoreSlots;
#[cfg(test)]
use s3lite_ports::ports::storage::StorageAPI;
#[cfg(test)]
use s3lite_rpc_client::cmd::peer_rest_client::rest;
#[cfg(test)]
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
#[cfg(test)]
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataRegistry, cfg};
#[cfg(test)]
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, SiteReplicationDiagnostics};
#[cfg(test)]
use s3lite_service_core::cmd::replication_types::ReplStat;
#[cfg(test)]
use s3lite_service_core::cmd::site_replication_types::{SRMetric, SRMetricsSummary, SRStats, SRStatus};
#[cfg(test)]
use s3lite_types::cmd::endpoint;
#[cfg(test)]
use s3lite_types::reloc::replication::new_xfer_stats;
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
use s3lite_msgp as msgp;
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

// MANUAL(msgp_gen): SRStats: integer int64 with Rust type Arc<AtomicI64>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====

#[cfg(test)]
mod tests;
