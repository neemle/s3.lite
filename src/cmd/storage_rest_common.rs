//! Facade: moved to the crate `s3lite-rpc-proto` (wave W3, tier-1 inter-node contract); the old `cmd` path keeps resolving.
//!
//! Seam: the crate's scanner messages are generic over the usage-cache payload, because `dataUsageCache` and
//! `dataUsageEntry` (cmd::data_usage_cache, split-plan step R12) still live here. The aliases below shadow the glob
//! import and instantiate them with the real types; the `UsageMsgp` impls adapt the generated inherent codecs. Delete
//! this block (and the type parameters in the crate) when the cache types move to s3lite-types.
use super::*;
use crate::prelude::*;

pub use s3lite_rpc_proto::cmd::storage_rest_common::*;

pub type nsScannerOptions = s3lite_rpc_proto::cmd::nsScannerOptions<dataUsageCache>;
pub type nsScannerResp = s3lite_rpc_proto::cmd::nsScannerResp<dataUsageEntry, dataUsageCache>;

impl UsageMsgp for dataUsageCache {
    fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        dataUsageCache::MarshalMsg(self, b)
    }
    fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        dataUsageCache::UnmarshalMsg(self, bts)
    }
}

impl UsageMsgp for dataUsageEntry {
    fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        dataUsageEntry::MarshalMsg(self, b)
    }
    fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        dataUsageEntry::UnmarshalMsg(self, bts)
    }
}
