use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::reloc::usage_cache::{admin_types, msgp};
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_kernel::domain::kernel::{pathx, units};
use std::collections::{HashMap, HashSet};
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::prelude::Result;
use std::io::{Read, Write};
use crate::reloc::usage_cache::scanner_log::{hash_path, read_zstd_payload};
use crate::reloc::usage_cache::constants::{DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2, DATA_USAGE_CACHE_VER_V3, DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5, DATA_USAGE_CACHE_VER_V6, DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9};
use crate::reloc::usage_cache::data_usage_hash::DataUsageHash;
use crate::reloc::usage_cache::data_usage_entry::DataUsageEntry;
use crate::reloc::usage_cache::data_usage_cache::DataUsageCache;
use crate::reloc::usage_cache::data_usage_cache_v2::DataUsageCacheV2;
use crate::reloc::usage_cache::data_usage_cache_v3::DataUsageCacheV3;
use crate::reloc::usage_cache::data_usage_cache_v4::DataUsageCacheV4;
use crate::reloc::usage_cache::data_usage_cache_v5::DataUsageCacheV5;
use crate::reloc::usage_cache::data_usage_cache_v6::DataUsageCacheV6;
use crate::reloc::usage_cache::data_usage_cache_v7::DataUsageCacheV7;
use crate::reloc::usage_cache::legacy_usage_cache::LegacyUsageCache;
use crate::reloc::usage_cache::data_usage_hash_map::DataUsageHashMap;

impl DataUsageCache {
pub fn flatten_childrens(&self, root: &DataUsageEntry) -> HashMap<String, DataUsageEntry> {
        let mut entries: HashMap<String, DataUsageEntry> = HashMap::new();
        for id in root.children.iter() {
            let mut entry = self.cache.get(id).cloned().unwrap_or_default();
            if entry.children.len() > 0 {
                entry = self.flatten(entry);
            }
            entries.insert(id.clone(), entry);
        }
        entries
    }

// flatten all children of the root into the root element and return it.
    pub fn flatten(&self, root: DataUsageEntry) -> DataUsageEntry {
        let mut root = root;
        let children: Vec<String> = root.children.iter().cloned().collect();
        for id in children.iter() {
            let mut entry = self.cache.get(id).cloned().unwrap_or_default();
            if entry.children.len() > 0 {
                entry = self.flatten(entry);
            }
            root.merge(entry);
        }
        root.children = DataUsageHashMap::default(); // nil
        root
    }
}

impl DataUsageCache {
// sizeRecursive returns the path as a flattened entry.
    pub fn size_recursive(&self, path: &str) -> Option<DataUsageEntry> {
        let root = self.find(path);
        if root.as_ref().is_none_or(|root| root.children.len() == 0) {
            return root;
        }
        let flat = self.flatten(root.unwrap());
        Some(flat)
    }

// totalChildrenRec returns the total number of children recorded.
    pub(crate) fn total_children_rec(&self, path: &str) -> usize {
        let root = self.find(path);
        if root.as_ref().is_none_or(|root| root.children.len() == 0) {
            return 0;
        }
        let root = root.unwrap();
        let mut n = root.children.len();
        for ch in root.children.iter() {
            n += self.total_children_rec(ch);
        }
        n
    }

// root returns the root of the cache.
    pub fn root(&self) -> Option<DataUsageEntry> {
        self.find(&self.info.name)
    }

// rootHash returns the root of the cache.
    pub(crate) fn root_hash(&self) -> DataUsageHash {
        hash_path(&self.info.name)
    }

// clone returns a copy of the cache with no references to the existing.
    pub fn clone_(&self) -> DataUsageCache {
        let mut clone = DataUsageCache {
            info: self.info.clone(),
            cache: HashMap::with_capacity(self.cache.len()),
        };
        for (k, value) in self.cache.iter() {
            clone.cache.insert(k.clone(), value.clone_());
        }
        clone
    }

// merge root of other into d.
    // children of root will be flattened before being merged.
    // Last update time will be set to the last updated.
    pub fn merge(&mut self, other: DataUsageCache) {
        let data_usage_cache = self;
        let mut existing_root = data_usage_cache.root();
        let other_root = other.root();
        if existing_root.is_none() && other_root.is_none() {
            return;
        }
        if other_root.is_none() {
            return;
        }
        let other_root = other_root.unwrap();
        if existing_root.is_none() {
            *data_usage_cache = other.clone_();
            return;
        }
        if other.info.last_update > data_usage_cache.info.last_update {
            data_usage_cache.info.last_update = other.info.last_update;
        }
        existing_root.as_mut().unwrap().merge(other_root.clone());
        let e_hash = data_usage_cache.root_hash();
        for key in other_root.children.iter() {
            let entry = other.cache.get(key).cloned().unwrap_or_default();
            let flat = other.flatten(entry);
            let mut existing = data_usage_cache.cache.get(key).cloned().unwrap_or_default();
            // If not found, merging simply adds.
            existing.merge(flat);
            data_usage_cache.replace_hashed(&DataUsageHash(key.clone()), Some(&e_hash), existing);
        }
    }
}

impl DataUsageCache {
// serialize the contents of the cache.
    pub fn serialize_to(&self, destination: &mut dyn Write) -> Result<()> {
        // Add version and compress.
        destination.write_all(&[DATA_USAGE_CACHE_VER_CURRENT])?;
        // TODO(port): zstd.WithEncoderLevel(SpeedFastest), WithWindowSize(1<<20), WithEncoderConcurrency(2)
        // d.EncodeMsg(mEnc): same bytes as MarshalMsg
        Ok(zstd::stream::copy_encode(&self.marshal_msg(Vec::new())[..], destination, 1)?)
    }

// deserialize the supplied byte slice into the cache.
    pub fn deserialize(&mut self, reader: &mut dyn Read) -> Result<()> {
        // a damaged cache is a failed load (the loader retries, falls back to the backup and finally starts
        // empty), never a panic
        msgp::decode_guard("dataUsageCache", || self.deserialize_unguarded(reader))
    }

pub(super) fn deserialize_unguarded(&mut self, reader: &mut dyn Read) -> Result<()> {
        let mut version_byte = [0u8; 1];
        if reader.read(&mut version_byte[..]).unwrap_or(0) != 1 {
            return Err(anyhow!("unexpected EOF"));
        }
        let ver = version_byte[0];
        match ver {
            DATA_USAGE_CACHE_VER_V1 => Err(anyhow!("cache version deprecated (will autoupdate)")),
            DATA_USAGE_CACHE_VER_V2 => self.load_legacy::<DataUsageCacheV2>(reader),
            DATA_USAGE_CACHE_VER_V3 => self.load_legacy::<DataUsageCacheV3>(reader),
            DATA_USAGE_CACHE_VER_V4 => self.load_legacy::<DataUsageCacheV4>(reader),
            DATA_USAGE_CACHE_VER_V5 => self.load_legacy::<DataUsageCacheV5>(reader),
            DATA_USAGE_CACHE_VER_V6 => self.load_legacy::<DataUsageCacheV6>(reader),
            DATA_USAGE_CACHE_VER_V7 => self.load_legacy::<DataUsageCacheV7>(reader),
            DATA_USAGE_CACHE_VER_CURRENT | DATA_USAGE_CACHE_VER_V9 => {
                // d.DecodeMsg(msgp.NewReader(dec))
                let raw = read_zstd_payload(reader)?;
                self.unmarshal_msg(&raw)?;
                Ok(())
            }
            _ => Err(anyhow!("dataUsageCache: unknown version: {}", ver)),
        }
    }

// loadLegacy decodes a cache file of an older version and migrates its entries to the current layout.
    pub(super) fn load_legacy<C: LegacyUsageCache>(&mut self, reader: &mut dyn Read) -> Result<()> {
        let raw = read_zstd_payload(reader)?;
        let mut dold = C::default();
        dold.decode(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
        dold.upgrade(self);
        Ok(())
    }
}
