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
use crate::cmd::metacache_entries::merge_entry::reserialize;
use crate::cmd::metacache_entries::merge_plan::MergePlan;
use crate::cmd::metacache_entries::duplicate_versions::DuplicateVersions;
use crate::cmd::metacache_entries::merger::Merger;

impl<'a, 'r> Merger<'a, 'r> {
// mergeDuplicates merges the versions of the entries in plan.toMerge into the best entry.
    // An entry that cannot be decoded is skipped; if the best cannot be decoded, the first decodable one takes over.
    pub(super) async fn merge_duplicates(&mut self, plan: &mut MergePlan) -> Result<()> {
        let xl = self.decoded_copy(plan.best_idx);
        let mut acc = DuplicateVersions { xl, versions: Vec::with_capacity(plan.to_merge.len() + 1) };
        if let Some(xl) = &acc.xl {
            acc.versions.push(xl.versions.clone());
        }
        for i in 0..plan.to_merge.len() {
            let index = plan.to_merge[i];
            self.merge_candidate(plan, index, &mut acc).await?;
        }

        if let Some(xl) = acc.xl {
            self.store_merged(plan.best_idx, xl, &acc.versions);
        }
        plan.to_merge.clear();
        Ok(())
    }

// mergeCandidate adds the versions of the entry at idx to acc, and advances its input unless the entry became
    // the best.
    pub(super) async fn merge_candidate(&mut self, plan: &mut MergePlan, index: usize, acc: &mut DuplicateVersions) -> Result<()> {
        let Some(xl2) = self.decoded_copy(index) else { return self.select_from(index).await };
        acc.versions.push(xl2.versions.clone());
        if acc.xl.is_some() {
            // Mark read, unless we added it as new "best".
            return self.select_from(index).await;
        }
        // Discard current "best"
        self.select_from(plan.best_idx).await?;
        plan.best_idx = index;
        acc.xl = Some(xl2);
        Ok(())
    }

// storeMerged merges all versions into xl and stores the result as metadata of the entry at bestIdx.
    pub(super) fn store_merged(&mut self, best_idx: usize, mut xl: XlMetaV2, versions: &[Vec<XlMetaV2ShallowVersion>]) {
        // Merge all versions. 'strict' doesn't matter since we only need one.
        xl.versions = merge_xlv2_versions(self.read_quorum as usize, true, 0, versions);
        let Some(meta) = reserialize(&xl) else { return };
        let best = self.top[best_idx].as_mut().unwrap();
        if best.reusable {
            meta_data_pool_put(std::mem::take(&mut best.metadata));
        }
        best.metadata = meta;
        best.cached = Some(Box::new(xl));
    }

// emitBest sends the entry at bestIdx unless it is a duplicate of the last sent name.
    // Returns false when the consumer is gone.
    pub(super) async fn emit_best(&mut self, best_idx: usize, last: &mut String) -> Result<bool> {
        let best = self.top[best_idx].as_ref().unwrap();
        if best.name <= *last {
            if self.host.debug_log() {
                console::debugln(&["mergeEntryChannels: discarding duplicate", &best.name, "<=", last.as_str()]);
            }
            return Ok(true);
        }
        let (name, best) = (best.name.clone(), best.clone());
        if !self.send(best).await? {
            return Ok(false);
        }
        *last = name;
        Ok(true)
    }
}
