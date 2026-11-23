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
use crate::reloc::usage_cache::scanner_log::{collect_compact_leaves, hash_path, mark_reachable, scanner_log_if, scanner_log_once_if};
use crate::reloc::usage_cache::constants::DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS;
use crate::reloc::usage_cache::data_usage_hash::DataUsageHash;
use crate::reloc::usage_cache::data_usage_entry::DataUsageEntry;
use crate::reloc::usage_cache::data_usage_cache_info::DataUsageCacheInfo;
use crate::reloc::usage_cache::compact_leaf::CompactLeaf;
use crate::reloc::usage_cache::data_usage_hash_map::DataUsageHashMap;

// dataUsageCache contains a cache of data usage entries latest version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCache")]
pub struct DataUsageCache {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntry>,
}

impl DataUsageCache {
// find a path in the cache.
    // Returns nil if not found.
    pub fn find(&self, path: &str) -> Option<DataUsageEntry> {
        let due = self.cache.get(&hash_path(path).key());
        due.map(std::clone::Clone::clone)
    }

// isCompacted returns whether an entry is compacted.
    // Returns false if not found.
    pub fn is_compacted(&self, hash: &DataUsageHash) -> bool {
        self.cache.get(&hash.key()).is_some_and(|due| due.compacted)
    }

// findChildrenCopy returns a copy of the children of the supplied hash.
    pub fn find_children_copy(&self, hash: &DataUsageHash) -> DataUsageHashMap {
        let ch = self.cache.get(&hash.string()).map(|element| element.children.clone()).unwrap_or_default();
        let mut res: DataUsageHashMap = DataUsageHashMap::with_capacity(ch.len());
        for k in ch.iter() {
            res.insert(k.clone());
        }
        res
    }

// searchParent will search for the parent of h.
    // This is an O(N*N) operation if there is no parent or it cannot be guessed.
    pub fn search_parent(&self, hash: &DataUsageHash) -> Option<DataUsageHash> {
        let want = hash.key();
        if let Some(index) = want.rfind('/')
            && let Some(entry) = self.find(&want[..index]) {
                let ok = entry.children.contains(&want);
                if ok {
                    let found = hash_path(&want[..index]);
                    return Some(found);
                }
            }
        for (k, value) in self.cache.iter() {
            let ok = value.children.contains(&want);
            if ok {
                let found = DataUsageHash(k.clone());
                return Some(found);
            }
        }
        None
    }

// deleteRecursive will delete an entry recursively, but not change its parent.
    pub fn delete_recursive(&mut self, hash: &DataUsageHash) {
        if let Some(existing) = self.cache.get(&hash.string()).cloned() {
            // Delete first if there should be a loop.
            self.cache.remove(&hash.key());
            for child in existing.children.iter() {
                self.delete_recursive(&DataUsageHash(child.clone()));
            }
        }
    }

// replace will add or replace an entry in the cache.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replace(&mut self, path: &str, parent: &str, entry: DataUsageEntry) {
        let hash = hash_path(path);
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        self.cache.insert(hash.key(), entry);
        if parent != "" {
            let phash = hash_path(parent);
            let mut parent_entry = self.cache.get(&phash.key()).cloned().unwrap_or_default();
            parent_entry.add_child(&hash);
            self.cache.insert(phash.key(), parent_entry);
        }
    }

// replaceHashed add or replaces an entry to the cache based on its hash.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn replace_hashed(&mut self, hash: &DataUsageHash, parent: Option<&DataUsageHash>, entry: DataUsageEntry) {
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        self.cache.insert(hash.key(), entry);
        if let Some(parent) = parent {
            let mut parent_entry = self.cache.get(&parent.key()).cloned().unwrap_or_default();
            parent_entry.add_child(hash);
            self.cache.insert(parent.key(), parent_entry);
        }
    }

// copyWithChildren will copy entry with hash from src if it exists along with any children.
    // If a parent is specified it will be added to that if not already there.
    // If the parent does not exist, it will be added.
    pub fn copy_with_children(&mut self, source: &DataUsageCache, hash: &DataUsageHash, parent: Option<&DataUsageHash>) {
        if self.cache.is_empty() {
            self.cache = HashMap::with_capacity(100);
        }
        let entry = match source.cache.get(&hash.string()) {
            Some(entry) => entry.clone(),
            None => return,
        };
        self.cache.insert(hash.key(), entry.clone());
        for ch in entry.children.iter() {
            if *ch == hash.key() {
                scanner_log_if(&GLOBAL_CONTEXT, anyhow!("dataUsageCache.copyWithChildren: Circular reference"), &[]);
                return;
            }
            self.copy_with_children(source, &DataUsageHash(ch.clone()), Some(hash));
        }
        if let Some(parent) = parent {
            let mut parent_entry = self.cache.get(&parent.key()).cloned().unwrap_or_default();
            parent_entry.add_child(hash);
            self.cache.insert(parent.key(), parent_entry);
        }
    }

// reduceChildrenOf will reduce the recursive number of children to the limit
    // by compacting the children with the least number of objects.
    pub fn reduce_children_of(&mut self, path: &DataUsageHash, limit: usize, compact_self: bool) {
        let data_usage_cache = self;
        let Some(entry) = data_usage_cache.cache.get(&path.key()).cloned() else {
            return;
        };
        if entry.compacted {
            return;
        }
        // If direct children have more, compact all.
        if entry.children.len() > limit && compact_self {
            let mut flat = data_usage_cache.size_recursive(&path.key()).unwrap();
            flat.compacted = true;
            data_usage_cache.delete_recursive(path);
            data_usage_cache.replace_hashed(path, None, flat);
            return;
        }
        let total_ = data_usage_cache.total_children_rec(&path.key());
        if total_ < limit {
            return;
        }

        // Appears to be printed with _S3LITE_SERVER_DEBUG=off
        // console.Debugf(" %d children found, compacting %v\n", total_, path)

        let mut leaves: Vec<CompactLeaf> = Vec::with_capacity(total_);
        // Collect current leaves that have children, adding path recursively.
        collect_compact_leaves(data_usage_cache, &mut leaves, path.clone());
        leaves.sort_by(|left, right| left.objects.cmp(&right.objects));
        data_usage_cache.compact_leaves(leaves, path, total_ as i64 - limit as i64, compact_self);
    }

// compactLeaves compacts the leaves with the fewest objects first until `remove` children are gone.
    pub(super) fn compact_leaves(&mut self, leaves: Vec<CompactLeaf>, path: &DataUsageHash, mut remove: i64, compact_self: bool) {
        let data_usage_cache = self;
        for leaf in leaves {
            if remove <= 0 {
                break;
            }
            let candidate = leaf.path;
            if candidate == *path && !compact_self {
                // We should be the biggest,
                // if we cannot compact ourself, we are done.
                break;
            }
            let removing = data_usage_cache.total_children_rec(&candidate.key());
            // An earlier compaction may have removed this entry together with its parent.
            let Some(mut flat) = data_usage_cache.size_recursive(&candidate.key()) else {
                continue;
            };
            // Appears to be printed with _S3LITE_SERVER_DEBUG=off
            // console.Debugf("compacting %v, removing %d children\n", candidate, removing)

            flat.compacted = true;
            data_usage_cache.delete_recursive(&candidate);
            data_usage_cache.replace_hashed(&candidate, None, flat);

            // Subtract removed children.
            remove -= removing as i64;
        }
    }

// forceCompact will force compact the cache of the top entry.
    // If the number of children is more than limit*100, it will compact self.
    // When above the limit a cleanup will also be performed to remove any possible abandoned entries.
    pub fn force_compact(&mut self, limit: usize) {
        let data_usage_cache = self;
        if data_usage_cache.cache.len() <= limit {
            return;
        }
        let top = hash_path(&data_usage_cache.info.name).key();
        let Some(top_e) = data_usage_cache.find(&top) else {
            scanner_log_if(&GLOBAL_CONTEXT, anyhow!("forceCompact: root not found"), &[]);
            return;
        };
        // If off by 2 orders of magnitude, compact self and log error.
        if top_e.children.len() > DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS {
            // If we still have too many children, compact self.
            scanner_log_once_if(
                &GLOBAL_CONTEXT,
                anyhow!("forceCompact: {:?} has {} children. Force compacting. Expect reduced scanner performance", data_usage_cache.info.name, top_e.children.len()),
                &data_usage_cache.info.name, &[],
            );
            let nm = hash_path(&data_usage_cache.info.name);
            data_usage_cache.reduce_children_of(&nm, limit, true);
        }
        if data_usage_cache.cache.len() <= limit {
            return;
        }
        data_usage_cache.remove_abandoned(top, &top_e);
    }

// removeAbandoned deletes every entry that cannot be reached from the top entry.
    pub(super) fn remove_abandoned(&mut self, top: String, top_e: &DataUsageEntry) {
        let data_usage_cache = self;
        // Check for abandoned entries.
        let mut found: HashSet<String> = HashSet::with_capacity(data_usage_cache.cache.len());

        // Mark all children recursively
        found.insert(top);
        mark_reachable(&data_usage_cache.cache, &mut found, top_e);

        // Delete all entries not found.
        data_usage_cache.cache.retain(|k, _| found.contains(k));
    }
}
