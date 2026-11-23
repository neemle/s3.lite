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
use crate::cmd::metacache_entries::match_side::MatchSide;
use crate::cmd::metacache_entries::metadata_resolution_params::MetadataResolutionParams;

// ResolveScan is the outcome of the first pass of `metaCacheEntries::resolve` over the entries.
#[derive(Default)]
pub(super) struct ResolveScan {
    // selected is the index of the directory or the object the others are compared with; None if there is none.
    pub(super) selected: Option<usize>,
    pub(super) dir_exists: i32,
    pub(super) objs_agree: i32,
    pub(super) objs_valid: i32,
}

impl ResolveScan {
// consider counts the entry at `index` and updates the selection.
    pub(super) fn consider(&mut self, entries: &mut [MetaCacheEntry], index: usize, params: &mut MetadataResolutionParams) {
        let entry = &mut entries[index];
        // Empty entry
        if entry.name.is_empty() {
            return;
        }

        if entry.is_dir() {
            self.dir_exists += 1;
            self.selected = Some(index);
            return;
        }

        // Get new entry metadata,
        // shallow decode.
        let Ok(xl) = entry.xlmeta() else { return };
        self.objs_valid += 1;

        // Add all valid to candidates.
        params.candidates.push(xl.versions.clone());

        // We select the first object we find as a candidate and see if all match that.
        // This is to quickly identify if all agree.
        let Some(selected) = self.selected else {
            self.selected = Some(index);
            self.objs_agree = 1;
            return;
        };
        // Names match, check meta; the selection is an earlier element.
        let (earlier, rest) = entries.split_at_mut(index);
        let (side, ok) = rest[0].matches(&mut earlier[selected], params.strict);
        if ok {
            self.selected = Some(if side == MatchSide::This { index } else { selected });
            self.objs_agree += 1;
        }
    }
}
