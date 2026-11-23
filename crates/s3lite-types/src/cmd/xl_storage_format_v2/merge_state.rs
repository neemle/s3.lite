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
use crate::cmd::xl_storage_format_v2::merge_versions::{count_xlv2_versions, single_null_version_streams};
use crate::cmd::xl_storage_format_v2::xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;
use crate::cmd::xl_storage_format_v2::null_recount::NullRecount;
use crate::cmd::xl_storage_format_v2::latest_vote::LatestVote;

/// The state of mergeXLV2Versions that selecting the latest version of a round needs.
pub(super) struct MergeState<'a> {
    pub(super) quorum: usize,
    pub(super) strict: bool,
    /// The streams before any pruning.
    pub(super) original_versions: &'a [Vec<XlMetaV2ShallowVersion>],
    /// Whether the original streams allow a null-version recount, once they are checked.
    pub(super) null_recount: Option<NullRecount>,
}

impl MergeState<'_> {
/// The latest of the tops, and whether it has the votes to be part of the result.
    pub(super) fn select_latest(&mut self, tops: &[XlMetaV2ShallowVersion], consistent: bool) -> (XlMetaV2ShallowVersion, bool) {
        if consistent {
            // All had the same signature, easy.
            return (tops[0].clone(), true);
        }
        let vote = self.resolve_latest(tops);
        (vote.latest, vote.count >= self.quorum)
    }

/// Finds the latest of the tops, which are not all the same.
    fn resolve_latest(&mut self, tops: &[XlMetaV2ShallowVersion]) -> LatestVote {
        let mut vote = LatestVote::default();
        for (i, ver) in tops.iter().enumerate() {
            if vote.consider(i, ver, tops, self.strict) {
                break;
            }
        }
        if vote.count < self.quorum {
            self.recount_null_versions(tops, &mut vote);
        }
        vote
    }

fn null_recount(&mut self) -> NullRecount {
        *self.null_recount.get_or_insert_with(|| {
            let single_null = single_null_version_streams(self.original_versions, false);
            // Availability-optimized writes can change EC while a drive
            // is offline. Only non-strict reads may recount these
            // ordinary null versions across separate modern EC groups.
            // Each stream holds just this version, so listing all
            // versions (decommission, rebalance) must recount too.
            let mixed_ec_null = !single_null && !self.strict && single_null_version_streams(self.original_versions, true);
            NullRecount { single_null, mixed_ec_null }
        })
    }

fn recount_null_versions(&mut self, tops: &[XlMetaV2ShallowVersion], vote: &mut LatestVote) {
        let NullRecount { single_null, mixed_ec_null } = self.null_recount();
        if !(single_null || mixed_ec_null) {
            return;
        }
        // A newer minority at the end can hide an older quorum from
        // the selection loop. Recount before discarding the null ID.
        let latest = vote.latest.clone();
        let (candidate, count) = count_xlv2_versions(tops, latest.header, latest, self.strict, mixed_ec_null);
        if count >= self.quorum {
            *vote = LatestVote { latest: candidate, count };
        }
    }
}
