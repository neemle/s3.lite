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
use crate::cmd::metacache_entries::merge_streams::MergeStreams;
use crate::cmd::metacache_entries::merge_hooks::MergeHooks;
use crate::cmd::metacache_entries::merger::Merger;

// compareVersionLists decides between two decoded entries of the same name: which side is preferred and whether
// the version lists match. If strict is false we allow signatures to mismatch.
pub(super) fn compare_version_lists(e_vers: &XlMetaV2, o_vers: &XlMetaV2, strict: bool) -> (MatchSide, bool) {
    // check both fileInfo's have same number of versions, if not skip
    // the `other` entry.
    if e_vers.versions.len() != o_vers.versions.len() {
        return (prefer_by_latest_modtime(e_vers, o_vers), false);
    }

    // Check if each version matches...
    let mut prefer: Option<MatchSide> = None;
    for (e_ver, o_ver) in e_vers.versions.iter().zip(o_vers.versions.iter()) {
        if e_ver.header == o_ver.header || headers_equal_ignoring_ec(&e_ver.header, &o_ver.header) {
            continue;
        }
        let side = if e_ver.header.sorts_before(o_ver.header) { MatchSide::This } else { MatchSide::Other };
        if !strict && e_ver.header.matches_not_strict(o_ver.header) {
            prefer.get_or_insert(side);
            continue;
        }
        return (prefer.unwrap_or(side), false);
    }
    // If we match, return e
    (prefer.unwrap_or(MatchSide::This), true)
}

// preferByLatestModtime picks the entry with the newest modtime, then the one with more versions.
fn prefer_by_latest_modtime(e_vers: &XlMetaV2, o_vers: &XlMetaV2) -> MatchSide {
    let e_time = e_vers.latest_modtime();
    let o_time = o_vers.latest_modtime();
    if e_time != o_time {
        return if e_time > o_time { MatchSide::This } else { MatchSide::Other };
    }
    // Tiebreak on version count.
    if e_vers.versions.len() > o_vers.versions.len() { MatchSide::This } else { MatchSide::Other }
}

// headersEqualIgnoringEc reports whether the headers only differ in their erasure coding parameters.
// One version has EC and the other doesn't - may have been written later.
fn headers_equal_ignoring_ec(left: &XlMetaV2VersionHeader, right: &XlMetaV2VersionHeader) -> bool {
    if left.has_ec() == right.has_ec() {
        return false;
    }
    let (mut left_copy, mut right_copy) = (left.clone(), right.clone());
    left_copy.ec_n = 0;
    left_copy.ec_m = 0;
    right_copy.ec_n = 0;
    right_copy.ec_m = 0;
    left_copy == right_copy
}

// mergeDisagreeing merges the versions of the candidates into a new entry for when the entries disagree.
pub(super) fn merge_disagreeing(selected: &MetaCacheEntry, params: &MetadataResolutionParams) -> (Option<MetaCacheEntry>, bool) {
    merged_entry(selected, params).map_or((None, false), |entry| (Some(entry), true))
}

// mergedEntry is the new entry of the versions that reach the quorum; None when nothing reaches it.
fn merged_entry(selected: &MetaCacheEntry, params: &MetadataResolutionParams) -> Option<MetaCacheEntry> {
    // If cached is nil we shall skip the entry.
    let cached = selected.cached.as_ref()?;

    // Merge if we have disagreement.
    // Create a new merged result.
    let mut merged = XlMetaV2 { meta_v: cached.meta_v.clone(), ..Default::default() };
    merged.versions = merge_xlv2_versions(params.obj_quorum as usize, params.strict, params.requested_versions as usize, &params.candidates);
    if merged.versions.is_empty() {
        return None;
    }

    // Reserialize: the merged xl.meta carries no inline data, so encoding it cannot fail (a failure would be logged by reserialize)
    let metadata = reserialize(&merged).unwrap_or_default();
    Some(MetaCacheEntry { name: selected.name.clone(), reusable: true, cached: Some(Box::new(merged)), metadata, ..Default::default() })
}

// reserialize encodes the xl.meta into a buffer of the metadata pool. An xl.meta that cannot be encoded is a bug of the
// caller: it is logged and the entry that would have carried it is dropped.
pub(super) fn reserialize(xl: &XlMetaV2) -> Option<Vec<u8>> {
    xl.append_to(meta_data_pool_get()).inspect_err(|error| bug_log_if(&Ctx::background(), Some(error), &[])).ok()
}

// versionsAfter returns the versions after the marker `afterV`, which is only valid for the first object that has
// versions; all versions if the marker is empty or not among them.
pub(super) fn versions_after<'v>(fiv: &'v FileInfoVersions, after_v: &mut String) -> &'v [FileInfo] {
    let mut fi_versions: &[FileInfo] = &fiv.versions;
    if !after_v.is_empty() {
        let vid_marker_idx = fiv.find_version_index(after_v);
        if vid_marker_idx >= 0 {
            fi_versions = &fi_versions[(vid_marker_idx + 1) as usize..];
        }
        after_v.clear();
    }
    fi_versions
}

// mergeCancelled is the error returned when the context ends while merging.
pub(super) fn merge_cancelled<T>(ctx: &Ctx) -> Result<T> {
    Err(anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled)).into())
}

// resolve is called only for groups containing a pending listing entry. All
// selected inputs are advanced (and their terminal errors checked) before it is
// called, so recovery never holds an object lock while waiting for input.
// TODO(port): resolve gets cloned entries rather than pointers into top; resolve is async (BoxFuture) since it does I/O.
pub async fn merge_entry_channels_with_resolver<'r>(host: &dyn MetacacheHost, ctx: &Ctx, streams: MergeStreams<'_>, hooks: MergeHooks<'_, 'r>) -> Result<()> {
    let MergeStreams { inputs: in_, output: out, read_quorum } = streams;
    let MergeHooks { terminal_err, resolve } = hooks;
    // defer xioutil.SafeClose(out) -- out is dropped (closed) on return.
    let top: Vec<Option<MetaCacheEntry>> = vec![None; in_.len()];
    let mut merger = Merger { host, ctx, in_, out, read_quorum, terminal_err, resolve, top, n_done: 0 };
    // Keep the single-input normal path allocation-free. Only a pending entry
    // requires looking ahead to observe its stream's terminal error first.
    if merger.in_.len() == 1 {
        return merger.merge_single().await;
    }
    merger.merge_many().await
}
