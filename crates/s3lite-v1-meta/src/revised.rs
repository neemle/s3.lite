//! An entry as a quorum of drives lists it: under the header of the revision they accepted.
use s3lite_stored_model::{Listed, Revision, VersionEntry, VersionKind};

use crate::rules::rank::kind_code;
use crate::wire::header::flags_of;

const KINDS: [VersionKind; 3] = [VersionKind::Object, VersionKind::DeleteMarker, VersionKind::Legacy];

/// The entry listed under the header the revision holds: what differs between the drives of one write is left out of a
/// revision, and a header that was written by an older release may differ from the one the content makes. The body of the
/// entry is the one it has.
pub fn revised(entry: &VersionEntry, revision: &Revision) -> VersionEntry {
    let kind = KINDS.into_iter().find(|kind| kind_code(*kind) == revision.kind);
    VersionEntry {
        listed: Listed {
            id: revision.id,
            modified_ns: revision.modified_ns,
            kind: kind.unwrap_or(entry.listed.kind),
        },
        fingerprint: revision.fingerprint,
        flags: flags_of(revision.flags),
        shards: revision.shards,
        ..entry.clone()
    }
}
