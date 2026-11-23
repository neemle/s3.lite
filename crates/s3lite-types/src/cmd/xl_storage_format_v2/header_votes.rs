use crate::cmd::xl_storage_format_v2::XlMetaV2ShallowVersion;

/// The tops that carry one header of the counted version: how many, and the last of them.
pub(super) struct HeaderVotes {
    pub(super) count: usize,
    pub(super) last: XlMetaV2ShallowVersion,
}
