//! The walks that look at the headers of the versions only, as the server's metadata buffer and the entries of its
//! listings decide them: what the first version that is not free is, for a record that is indexed or older.
use s3lite_msgp as msgp;
use s3lite_stored_model::StoredVersion;
use s3lite_types::cmd::is_xl2_v1_format;

use super::{DELETE_MARKER, FREE_VERSION, block, counted, header, indexed, older};
use crate::naming::V1Naming;

/// What the walk over the headers of a metadata block meets first.
enum Top {
    /// The block does not say how many versions it holds in a way the server accepts.
    Refused,
    Empty,
    /// A header that cannot be read stands before the first version that is not free.
    Unreadable,
    /// The type of the first version that is not free.
    Listed(u8),
    /// Every version is free, or the bytes end before one that is not.
    Hidden,
}

fn top(metadata: &[u8]) -> Top {
    let Ok((form, _, count, mut rest)) = counted(metadata) else {
        return Top::Refused;
    };
    if count == 0 {
        return Top::Empty;
    }
    for _ in 0..count {
        let Ok((head, after_head)) = msgp::read_bytes_zc(rest) else {
            return Top::Hidden;
        };
        let Ok((_, after)) = msgp::read_bytes_zc(after_head) else {
            return Top::Hidden;
        };
        rest = after;
        match header::decode(head, form) {
            Err(_) => return Top::Unreadable,
            Ok(found) if found.flags & FREE_VERSION != 0 => {}
            Ok(found) => return Top::Listed(found.kind),
        }
    }
    Top::Hidden
}

/// A decision over a record, as the entry of a listing makes it: one that is not of the format is decided as none of
/// it, one that cannot be read is decided as true.
fn of_entry(
    naming: &V1Naming,
    record: &[u8],
    in_block: fn(Top) -> bool,
    in_versions: fn(&[StoredVersion]) -> bool,
) -> bool {
    if !is_xl2_v1_format(record) {
        return false;
    }
    match indexed(record) {
        Some(rest) => block(rest).map_or(true, |(metadata, _)| in_block(top(metadata))),
        None => older::read(naming, record).map_or(true, |stored| in_versions(&stored.versions)),
    }
}

fn free(version: &StoredVersion) -> bool {
    version.header.flags & FREE_VERSION != 0
}

/// Whether the latest version that is not a free one is a delete marker, or there is none.
pub(crate) fn latest_is_delete_marker(naming: &V1Naming, record: &[u8]) -> bool {
    let in_block = |top| match top {
        Top::Refused | Top::Unreadable => false,
        Top::Empty | Top::Hidden => true,
        Top::Listed(kind) => kind == DELETE_MARKER,
    };
    let in_versions = |versions: &[StoredVersion]| {
        let latest = versions.iter().find(|version| !free(version));
        latest.is_none_or(|version| version.header.kind == DELETE_MARKER)
    };
    of_entry(naming, record, in_block, in_versions)
}

/// Whether every version is a free one.
pub(crate) fn all_free_versions(naming: &V1Naming, record: &[u8]) -> bool {
    let in_block = |top| match top {
        Top::Refused | Top::Listed(_) => false,
        Top::Empty | Top::Unreadable | Top::Hidden => true,
    };
    let in_versions = |versions: &[StoredVersion]| versions.iter().all(free);
    of_entry(naming, record, in_block, in_versions)
}

/// Whether the record is indexed and its latest version that is not free is not a delete marker.
pub(crate) fn shows_in_listing(record: &[u8]) -> bool {
    let Some((metadata, _)) = indexed(record).and_then(|rest| block(rest).ok()) else {
        return false;
    };
    match top(metadata) {
        Top::Refused => true,
        Top::Listed(kind) => kind != DELETE_MARKER,
        Top::Empty | Top::Unreadable | Top::Hidden => false,
    }
}
