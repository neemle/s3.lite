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
use crate::cmd::xl_storage_format_v2::merge_versions::count_xlv2_versions;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;

/// The latest version found among the tops, and how many of them agree on it.
#[derive(Default)]
pub(super) struct LatestVote {
    pub(super) latest: XlMetaV2ShallowVersion,
    pub(super) count: usize,
}

impl LatestVote {
/// Takes the top at index i into account. Returns true when the counting is settled.
    pub(super) fn consider(
        &mut self,
        i: usize,
        ver: &XlMetaV2ShallowVersion,
        tops: &[XlMetaV2ShallowVersion],
        strict: bool,
    ) -> bool {
        if ver.header == self.latest.header {
            self.count += 1;
            return false;
        }
        if i == 0 || ver.header.sorts_before(self.latest.header) {
            let matches_latest = !strict && ver.header.matches_not_strict(self.latest.header);
            self.count = if i == 0 || !matches_latest { 1 } else { self.count + 1 };
            self.latest = ver.clone();
            return false;
        }

        // Mismatch, but older.
        if !strict && ver.header.matches_not_strict(self.latest.header) {
            self.count += 1;
            return false;
        }
        if ver.header.version_id == self.latest.header.version_id {
            // Version IDs match, but otherwise unable to resolve.
            // We are either strict, or don't have enough information to match.
            // Switch to a pure counting algo.
            (self.latest, self.count) = count_xlv2_versions(tops, ver.header, self.latest.clone(), strict, false);
            return true;
        }
        false
    }
}
