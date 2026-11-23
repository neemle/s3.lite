use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use crate::s3_client::pkg::tags;
use crate::bucket_replication::constants::{REPLICATE_ALL, REPLICATE_METADATA, REPLICATE_NONE};
use crate::bucket_replication::replication_replicate::comparable_metadata;
use crate::bucket_replication::target_replication::{retention_removed_at_source, target_retention_confirmed_absent};

/// A version of the source compared with what the target reports for the version.
pub struct ReplicaComparison<'a> {
    pub(super) source: &'a ObjectInfo,
    pub(super) replica: &'a s3c::ObjectInfo,
    pub(super) op_type: replication::Type,
}

impl<'a> ReplicaComparison<'a> {
    pub fn new(source: &'a ObjectInfo, replica: &'a s3c::ObjectInfo, op_type: replication::Type) -> Self {
        Self { source, replica, op_type }
    }

    /// nullVersionExcludedFromResync reports the exclusion at the head of getReplicationAction, kept
    /// verbatim from upstream: an existing object resync leaves a null version alone when the source
    /// modification time is later than the one the target reports, without comparing anything else.
    pub fn null_version_excluded_from_resync(&self) -> bool {
        self.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE &&
            self.source.mod_time.timestamp() > self.replica.last_modified.timestamp() && self.source.version_id == NULL_VERSION_ID
    }

    /// returns replicationAction by comparing metadata between source and target
    pub fn action(&self) -> ReplicationAction {
        if self.null_version_excluded_from_resync() {
            return REPLICATE_NONE;
        }
        if self.needs_full_copy() {
            return REPLICATE_ALL;
        }
        if self.source.content_type != self.replica.content_type || self.content_encoding_differs() || self.tags_differ() || self.has_tagging_timestamp() || self.compared_metadata_differs() {
            return REPLICATE_METADATA;
        }
        REPLICATE_NONE
    }

    /// replicationActionForTarget returns the action for a source version against a destination that
    /// answered HEAD. It is getReplicationAction plus the confirmation that a removed retention which
    /// compares as in sync really is: see targetRetentionConfirmedAbsent.
    pub async fn action_for_target(&self, ctx: &Ctx, target: &dyn ObjectRetentionGetter, bucket: &str, object: &str) -> ReplicationAction {
        let action = self.action();
        if action != REPLICATE_NONE || !retention_removed_at_source(self.source) {
            return action;
        }
        // A null version the resync deliberately leaves alone is not a comparison result, so it is
        // not the confirmation's to reopen.
        if self.null_version_excluded_from_resync() || target_retention_confirmed_absent(ctx, target, bucket, object, &self.source.version_id).await {
            return action;
        }
        REPLICATE_METADATA
    }

    fn needs_full_copy(&self) -> bool {
        let (source, replica) = (self.source, self.replica);
        source.e_tag != replica.e_tag ||
            source.version_id != replica.version_id ||
            source.get_actual_size().unwrap_or_default() != replica.size ||
            source.delete_marker != replica.is_delete_marker ||
            source.mod_time.timestamp() != replica.last_modified.timestamp()
    }

    fn content_encoding_differs(&self) -> bool {
        if self.source.content_encoding.is_empty() {
            return false;
        }
        let metadata = &self.replica.metadata;
        match metadata.get(xhttp::CONTENT_ENCODING).or_else(|| metadata.get(&xhttp::CONTENT_ENCODING.to_lowercase())) {
            Some(encoding) => encoding.join(",") != self.source.content_encoding,
            None => true,
        }
    }

    fn tags_differ(&self) -> bool {
        let source_tags: HashMap<String, String> = tags::parse_object_tags(&self.source.user_tags).ok().map_or_default(|tags| tags.to_map());
        let replica_tags: HashMap<String, String> = self.replica.user_tags.iter().map(|(key, value)| (key.clone(), value.clone())).collect();
        (self.replica.user_tag_count > 0 && replica_tags != source_tags) || (self.replica.user_tag_count as usize != source_tags.len())
    }

    /// HEAD does not report the tag revision. Equal values can hide a newer
    /// deletion or re-addition, so scheduled metadata/heal work must deliver it.
    /// Completed objects are still excluded by the existing scanner gates.
    fn has_tagging_timestamp(&self) -> bool {
        let (_, found) = CaseInsensitiveMap(&self.source.user_defined).lookup(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"));
        found
    }

    /// compare metadata on both maps to see if meta is identical
    fn compared_metadata_differs(&self) -> bool {
        let source = comparable_metadata(self.source.user_defined.iter().map(|(key, value)| (key.as_str(), value.clone())));
        let replica = comparable_metadata(self.replica.metadata.iter().map(|(key, values)| (key.as_str(), values.join(","))));
        source != replica
    }
}
