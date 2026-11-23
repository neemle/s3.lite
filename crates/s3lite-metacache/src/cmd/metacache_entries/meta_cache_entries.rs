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
use crate::cmd::metacache_entries::merge_entry::merge_disagreeing;
use crate::cmd::metacache_entries::metadata_resolution_params::MetadataResolutionParams;
use crate::cmd::metacache_entries::resolve_scan::ResolveScan;
use crate::cmd::metacache_entries::meta_cache_entries_sorted::MetaCacheEntriesSorted;

// metaCacheEntries is a slice of metacache entries.
#[derive(Clone, Default)]
pub struct MetaCacheEntries(pub Vec<MetaCacheEntry>);

impl std::ops::Deref for MetaCacheEntries {
    type Target = Vec<MetaCacheEntry>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for MetaCacheEntries {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl MetaCacheEntries {
// sort entries by name.
    // m is sorted and a sorted metadata object is returned.
    // Changes to m will also be reflected in the returned object.
    // TODO(port): Go shares the backing array; here the sorted object takes ownership of m.
    pub fn sort(mut self) -> MetaCacheEntriesSorted {
        if self.is_sorted() {
            return MetaCacheEntriesSorted { entries: self, ..Default::default() };
        }
        self.0.sort_by(|left, right| left.name.cmp(&right.name));
        MetaCacheEntriesSorted { entries: self, ..Default::default() }
    }

// isSorted returns whether the objects are sorted.
    // This is usually orders of magnitude faster than actually sorting.
    pub fn is_sorted(&self) -> bool {
        self.0.windows(2).all(|w| !(w[1].name < w[0].name))
    }
}

impl MetaCacheEntries {
// resolve multiple entries.
    // entries are resolved by majority, then if tied by mod-time and versions.
    // Names must match on all entries in m.
    // TODO(port): Go returns a pointer into m (or a new entry); here a clone of the selected entry is returned.
    pub fn resolve(&mut self, params: &mut MetadataResolutionParams) -> (Option<MetaCacheEntry>, bool) {
        let entries = &mut self.0;
        if entries.is_empty() {
            return (None, false);
        }

        if params.candidates.capacity() < entries.len() {
            params.candidates = Vec::with_capacity(entries.len());
        }
        params.candidates.clear();
        let mut scan = ResolveScan::default();
        for index in 0..entries.len() {
            scan.consider(entries, index, params);
        }
        let selected = scan.selected.map(|index| &entries[index]);

        // Return dir entries, if enough...
        if let Some(selected) = selected
            && selected.is_dir()
            && scan.dir_exists >= params.dir_quorum
        {
            return (Some(selected.clone()), true);
        }

        // If we would never be able to reach read quorum.
        if scan.objs_valid < params.obj_quorum {
            return (None, false);
        }

        // Nothing readable was selected (quorum 0 and no directory or decodable entry): Go dereferences a nil
        // pointer here.
        let Some(selected) = selected else { return (None, false) };

        // If all objects agree.
        if scan.objs_agree == scan.objs_valid {
            return (Some(selected.clone()), true);
        }
        merge_disagreeing(selected, params)
    }

// firstFound returns the first found and the number of set entries.
    pub fn first_found(&self) -> (Option<&MetaCacheEntry>, usize) {
        let mut named = self.0.iter().filter(|entry| !entry.name.is_empty());
        let first = named.next();
        (first, usize::from(first.is_some()) + named.count())
    }

// names will return all names in order.
    // Since this allocates it should not be used in critical functions.
    pub fn names(&self) -> Vec<String> {
        let mut res: Vec<String> = Vec::with_capacity(self.0.len());
        for object in self.0.iter() {
            res.push(object.name.clone());
        }
        res
    }
}
