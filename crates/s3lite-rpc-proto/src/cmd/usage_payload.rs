//! The scanner's usage-cache payload types as `UsageMsgp` payloads: `dataUsageCache` and `dataUsageEntry` live in
//! `s3lite-types` (relocation step R12), whose generated msgp codecs are adapted to the seam trait here, so the root
//! crate can instantiate `nsScannerOptions` / `nsScannerResp` with them (the orphan rule forbids the impls there).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::storage_rest_common::UsageMsgp;
use crate::prelude::*;
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};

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
