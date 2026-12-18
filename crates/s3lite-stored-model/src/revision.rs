use crate::journal::ShardCounts;
use crate::version::{Fingerprint, VersionId};

/// What identifies one revision of a version: the header it is listed under and a strong digest of its content. The header
/// has the fields that differ between the drives of one write left out, so the revisions a set holds of one write are equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision {
    pub id: VersionId,
    pub modified_ns: i64,
    pub kind: u8,
    pub fingerprint: Fingerprint,
    pub flags: u8,
    pub shards: ShardCounts,
    pub digest: [u8; 32],
}
