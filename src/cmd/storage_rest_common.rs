//! Facade: moved to the crate `s3lite-rpc-proto` (wave W3, tier-1 inter-node contract); the old `cmd` path keeps resolving.
//!
//! Seam: the crate's scanner messages are generic over the usage-cache payload (`UsageMsgp`). The aliases below shadow
//! the glob import and instantiate them with the real types, which now live in s3lite-types (R12); the `UsageMsgp`
//! impls for them are in s3lite-rpc-proto (`cmd::usage_payload`). The type parameters can be dropped from the crate.
use super::*;
use crate::prelude::*;

pub use s3lite_rpc_proto::cmd::storage_rest_common::*;

pub type nsScannerOptions = s3lite_rpc_proto::cmd::nsScannerOptions<dataUsageCache>;
pub type nsScannerResp = s3lite_rpc_proto::cmd::nsScannerResp<dataUsageEntry, dataUsageCache>;
