use s3lite_types::reloc::iam::IAMUserType;
use s3lite_time::Timestamp;

// A policy mapping change that was stored: what the peers and the replication peers are told.
pub(super) struct PolicyMappingChange<'a> {
    pub(super) name: &'a str,
    pub(super) user_type: IAMUserType,
    pub(super) is_group: bool,
    pub(super) updated_at: Timestamp,
    pub(super) effective_policies: &'a [String],
}
