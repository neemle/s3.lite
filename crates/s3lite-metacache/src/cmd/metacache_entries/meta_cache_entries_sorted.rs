use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, FileInfoVersions, ObjectInfo, XlMetaV2,
    XlMetaV2ShallowVersion, XlMetaV2VersionHeader, get_file_info, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format, merge_xlv2_versions, meta_data_pool_get,
    meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use crate::prelude::Result;
use std::sync::Arc;
use crate::cmd::support::bug_log_if;
use crate::host::MetacacheHost;
use s3lite_ctx::Ctx;
use crate::internal::bucket::versioning;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::domain::kernel::pathx;
use crate::pkg::console;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::cmd::metacache_entries::meta_cache_entry::MetaCacheEntry;
use crate::cmd::metacache_entries::merge_entry::versions_after;
use crate::cmd::metacache_entries::meta_cache_entries::MetaCacheEntries;
use crate::cmd::metacache_entries::list_scope::ListScope;
use crate::cmd::metacache_entries::object_listing::ObjectListing;

// metaCacheEntriesSorted contains metacache entries that are sorted.
#[derive(Clone, Default)]
pub struct MetaCacheEntriesSorted {
    pub entries: MetaCacheEntries,
    // list id is not serialized
    pub list_id: String,
    // Reuse buffers
    pub reuse: bool,
    // Contain the last skipped object after an ILM expiry evaluation
    pub last_skipped_entry: String,
}

impl MetaCacheEntriesSorted {
// fileInfoVersions converts the metadata to FileInfoVersions where possible.
    // Metadata that cannot be decoded is skipped.
    pub async fn file_info_versions(&mut self, scope: &ListScope<'_>, after_v: &str) -> Vec<ObjectInfo> {
        let mut after_v = after_v.to_string();
        let mut listing = ObjectListing::new(scope, self.len()).await;

        for entry in self.entries.0.iter_mut() {
            if !listing.roll_up(entry) {
                continue;
            }
            let Ok(fiv) = entry.file_info_versions(scope.bucket) else { continue };
            for version in versions_after(&fiv, &mut after_v).iter().filter(|version| version.version_purge_status().empty()) {
                listing.push_object(version, &entry.name);
            }
        }

        listing.objects
    }

// fileInfos converts the metadata to ObjectInfo where possible.
    // Metadata that cannot be decoded is skipped.
    pub async fn file_infos(&mut self, scope: &ListScope<'_>) -> Vec<ObjectInfo> {
        let mut listing = ObjectListing::new(scope, self.len()).await;

        for entry in self.entries.0.iter_mut() {
            if !listing.roll_up(entry) {
                continue;
            }
            if let Ok(fi) = entry.file_info(scope.bucket)
                && fi.version_purge_status().empty()
            {
                listing.push_object(&fi, &entry.name);
            }
        }

        listing.objects
    }

// forwardTo will truncate m so only entries that are s or after is in the list.
    pub fn forward_to(&mut self, text: &str) {
        if text == "" {
            return;
        }
        let index = self.entries.0.partition_point(|entry| !(entry.name.as_str() >= text));
        if self.reuse {
            for i in 0..index {
                let entry = &mut self.entries.0[i];
                meta_data_pool_put(std::mem::take(&mut entry.metadata));
            }
        }

        self.entries.0.drain(..index);
    }

// forwardPast will truncate m so only entries that are after s is in the list.
    pub fn forward_past(&mut self, text: &str) {
        if text == "" {
            return;
        }
        let index = self.entries.0.partition_point(|entry| !(entry.name.as_str() > text));
        if self.reuse {
            for i in 0..index {
                let entry = &mut self.entries.0[i];
                meta_data_pool_put(std::mem::take(&mut entry.metadata));
            }
        }
        self.entries.0.drain(..index);
    }
}

impl MetaCacheEntriesSorted {
// merge will merge other into m.
    // If the same entries exists in both and metadata matches only one is added,
    // otherwise the entry from m will be placed first.
    // Operation time is expected to be O(n+m).
    pub fn merge(&mut self, other: MetaCacheEntriesSorted, limit: i32) {
        let mut merged: MetaCacheEntries = MetaCacheEntries(Vec::with_capacity(self.len() + other.len()));
        let a_owned: Vec<MetaCacheEntry> = self.entries().0.clone();
        let b_owned: Vec<MetaCacheEntry> = other.entries().0.clone();
        let mut left: &[MetaCacheEntry] = &a_owned;
        let mut right: &[MetaCacheEntry] = &b_owned;
        while !left.is_empty() && !right.is_empty() {
            if left[0].name == right[0].name && left[0].metadata == right[0].metadata {
                // Same, discard one.
                merged.push(left[0].clone());
                left = &left[1..];
                right = &right[1..];
            } else if left[0].name < right[0].name {
                merged.push(left[0].clone());
                left = &left[1..];
            } else {
                merged.push(right[0].clone());
                right = &right[1..];
            }
            if limit > 0 && merged.len() >= limit as usize {
                break;
            }
        }
        // Append anything left.
        if limit < 0 || merged.len() < limit as usize {
            merged.extend_from_slice(left);
            merged.extend_from_slice(right);
        }
        self.entries = merged;
    }

// filterPrefix will filter m to only contain entries with the specified prefix.
    pub fn filter_prefix(&mut self, text: &str) {
        if text == "" {
            return;
        }
        self.forward_to(text);
        for i in 0..self.entries.len() {
            if !self.entries[i].has_prefix(text) {
                self.entries.0.truncate(i);
                break;
            }
        }
    }

// truncate the number of entries to maximum n.
    pub fn truncate(&mut self, n: usize) {
        if self.entries.len() <= n {
            return;
        }
        if self.reuse {
            for entry in &mut self.entries.0[n..] {
                meta_data_pool_put(std::mem::take(&mut entry.metadata));
            }
        }
        self.entries.0.truncate(n);
    }

// len returns the number of objects and prefix dirs in m.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

// entries returns the underlying objects as is currently represented.
    pub fn entries(&self) -> &MetaCacheEntries {
        &self.entries
    }
}
