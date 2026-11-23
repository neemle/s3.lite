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
mod tests;
