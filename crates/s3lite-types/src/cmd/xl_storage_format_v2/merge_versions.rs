use s3lite_msgp as msgp;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v1::{ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid};
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::metaprefix::{
    MetaPrefix, has_internal_prefix, has_internal_prefix_longer, to_logical,
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use indexmap::IndexMap;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{corrupt_guard, hash_deterministic_bytes, hash_deterministic_string};
use crate::reloc::ilm::{
    TRANSITIONED_OBJECT_NAME, TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER,
    is_restored_object_on_disk,
};
use crate::reloc::misc::get_internal_replication_state;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use crate::internal::bucket::{lifecycle, replication};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV, X_SRV_HEALING,
    parse_internal_replication_state,
};
use crate::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS, REPLICA_TIMESTAMP, equals};
use crate::internal::bpool;
use crate::internal::config::storageclass;
use crate::cmd::subsys_log::storage_log_if;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use crate::cmd::xl_storage_delete_marker::delete_marker_metadata;
use crate::domain::types::typed_errors::RequestError;
use crate::cmd::xl_storage_format_v2::constants::OBJECT_TYPE;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version_header::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;
use crate::cmd::xl_storage_format_v2::merge_state::MergeState;
use crate::cmd::xl_storage_format_v2::header_votes::HeaderVotes;

/// mergeXLV2Versions will merge all versions, typically from different disks
/// that have at least quorum entries in all metas.
/// Each version slice should be sorted.
/// Quorum must be the minimum number of matching metadata files.
/// Quorum should be > 1 and <= len(versions).
/// If strict is set to false, entries that match type
pub fn merge_xlv2_versions(quorum: usize, strict: bool, requested_versions: usize, versions: &[Vec<XlMetaV2ShallowVersion>]) -> Vec<XlMetaV2ShallowVersion> {
    let quorum = quorum.max(1);
    if let Some(trivial) = merge_trivial_cases(quorum, versions) {
        return trivial;
    }
    // No need for non-strict checks if quorum is 1.
    let strict = strict || quorum == 1;
    // Keep the original stream shapes: pruning must not make a versioned object
    // eligible for the single null-version recount below.
    let mut state = MergeState { quorum, strict, original_versions: versions, null_recount: None };
    // Shallow copy input
    let mut versions: Vec<Vec<XlMetaV2ShallowVersion>> = versions.to_vec();

    let mut n_versions: usize = 0; // captures all non-free versions

    // Our result
    let mut merged: Vec<XlMetaV2ShallowVersion> = Vec::with_capacity(versions[0].len());
    let mut tops: Vec<XlMetaV2ShallowVersion> = Vec::with_capacity(versions.len());
    loop {
        // Step 1 create slice with all top versions.
        let consistent = gather_top_versions(&versions, &mut tops);

        // Check if done...
        if tops.len() < quorum {
            // We couldn't gather enough for quorum
            break;
        }

        let (latest, selected) = state.select_latest(&tops, consistent);
        if selected {
            merged.push(latest.clone());

            // Calculate latest 'n' non-free versions.
            n_versions += usize::from(!latest.header.free_version());
        }

        // Remove from all streams up until latest modtime or if selected.
        for stream in versions.iter_mut() {
            prune_stream(stream, &latest, &merged);
        }

        if requested_versions > 0 && requested_versions == n_versions {
            merged.extend(versions[0].iter().cloned());
            break;
        }
    }
    merged
}

/// The result when there is nothing to merge: too few streams for the quorum, or a single stream.
fn merge_trivial_cases(quorum: usize, versions: &[Vec<XlMetaV2ShallowVersion>]) -> Option<Vec<XlMetaV2ShallowVersion>> {
    if versions.len() < quorum {
        return Some(Vec::new());
    }
    if versions.len() == 1 {
        return Some(versions[0].clone());
    }
    None
}

/// Collects the top version of every stream into `tops`. Returns whether all of them have the same signature.
fn gather_top_versions(versions: &[Vec<XlMetaV2ShallowVersion>], tops: &mut Vec<XlMetaV2ShallowVersion>) -> bool {
    tops.clear();
    let mut top_sig = XlMetaV2VersionHeader::default();
    let mut consistent = true; // Are all signatures consistent (shortcut)
    for vers in versions.iter() {
        let Some(ver) = vers.first() else {
            consistent = false;
            continue;
        };
        if tops.len() == 0 {
            consistent = true;
            top_sig = ver.header;
        } else {
            consistent = consistent && ver.header == top_sig;
        }
        tops.push(ver.clone());
    }
    consistent
}

/// Removes from the stream the versions up until the latest modtime or the selected version.
fn prune_stream(
    stream: &mut Vec<XlMetaV2ShallowVersion>,
    latest: &XlMetaV2ShallowVersion,
    merged: &[XlMetaV2ShallowVersion],
) {
    let vers = stream.clone();
    for ver in vers.iter() {
        // Truncate later modtimes, not selected; matches; and non-empty version and type matches.
        if ver.header.mod_time > latest.header.mod_time
            || ver.header == latest.header
            || latest.header.version_id == ver.header.version_id
        {
            stream.remove(0);
            continue;
        }
        // Skip versions with version id we already emitted.
        for merged_v in merged.iter() {
            if ver.header.version_id == merged_v.header.version_id {
                stream.remove(0);
            }
        }
        // Keep top entry (and remaining)...
        break;
    }
}

/// singleNullVersionStreams excludes histories and other version types from the
/// additional recount. Check the original inputs, before any stream is pruned.
/// Mixed EC groups require known modern EC headers on every non-empty stream.
pub(crate) fn single_null_version_streams(versions: &[Vec<XlMetaV2ShallowVersion>], allow_mixed_ec: bool) -> bool {
    let mut ec = XlMetaV2VersionHeader::default();
    let mut have_ec = false;
    for stream in versions.iter() {
        if stream.len() == 0 {
            continue;
        }
        if stream.len() != 1 {
            return false;
        }
        let header = stream[0].header;
        if header.version_id != [0u8; 16] || header.type_ != OBJECT_TYPE || header.free_version() {
            return false;
        }
        if allow_mixed_ec && !header.has_ec() {
            return false;
        }
        if !allow_mixed_ec && have_ec && (header.ec_n != ec.ec_n || header.ec_m != ec.ec_m) {
            return false;
        }
        ec = header;
        have_ec = true;
    }
    have_ec
}

/// countXLV2Versions selects the most frequent compatible header for reference's
/// VersionID and the last matching entry. The mixed-EC null-version recount adds
/// a stable EC tiebreak without changing the ordinary counting path.
pub(crate) fn count_xlv2_versions(tops: &[XlMetaV2ShallowVersion], reference: XlMetaV2VersionHeader, latest: XlMetaV2ShallowVersion, strict: bool, allow_mixed_ec: bool) -> (XlMetaV2ShallowVersion, usize) {
    let mut latest = latest;
    let mut latest_count: usize = 0;
    for (header, vote) in count_header_votes(tops, reference, strict, allow_mixed_ec) {
        if vote.count < latest_count || vote.count == latest_count && keeps_latest_on_tie(latest.header, header, allow_mixed_ec) {
            continue;
        }
        latest = vote.last;
        latest_count = vote.count;
    }
    (latest, latest_count)
}

/// The tops that carry each header of reference's VersionID, in the order of their first appearance (so that the choice
/// among equal votes does not depend on a hash seed).
fn count_header_votes(
    tops: &[XlMetaV2ShallowVersion],
    reference: XlMetaV2VersionHeader,
    strict: bool,
    allow_mixed_ec: bool,
) -> IndexMap<XlMetaV2VersionHeader, HeaderVotes> {
    let mut votes: IndexMap<XlMetaV2VersionHeader, HeaderVotes> = IndexMap::with_capacity(tops.len());
    for top in tops.iter() {
        let mut header = top.header;
        if header.version_id != reference.version_id {
            continue;
        }
        if !strict {
            // The narrow null-version recount can consider other EC groups,
            // but EcN/EcM stay in the map key: their votes never combine.
            if !allow_mixed_ec && !header.matches_ec(reference) {
                continue;
            }
            header.signature = [0u8; 4];
        }
        let entry = votes.entry(header).or_insert_with(|| HeaderVotes { count: 0, last: top.clone() });
        entry.count += 1;
        entry.last = top.clone();
    }
    votes
}

/// Whether the current latest header wins over k when both have the same number of votes.
fn keeps_latest_on_tie(latest: XlMetaV2VersionHeader, k: XlMetaV2VersionHeader, allow_mixed_ec: bool) -> bool {
    if !allow_mixed_ec {
        return latest.sorts_before(k);
    }
    let mut current = latest;
    current.signature = [0u8; 4];
    // Signatures are not part of these groups. Use EC counts as
    // the final tiebreak when the existing sort fields are equal.
    current.sorts_before(k)
        || !k.sorts_before(current) && (current.ec_m > k.ec_m || current.ec_m == k.ec_m && current.ec_n > k.ec_n)
}
