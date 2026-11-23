//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/site-replication-utils_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
#[cfg(test)]
use s3lite_service_core::cmd::cfg;
#[cfg(test)]
use s3lite_service_core::cmd::replication_types::{RESYNC_COMPLETED, RESYNC_PENDING, RESYNC_STARTED};
#[cfg(test)]
use s3lite_service_core::cmd::site_replication_types::SiteResyncStatus;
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

#[cfg(test)]
mod tests;
