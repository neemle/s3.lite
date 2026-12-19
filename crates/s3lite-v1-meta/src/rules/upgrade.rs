use chrono::{DateTime, Timelike, Utc};
use s3lite_stored_model::{DeleteMarker, Parts, Version, VersionEntry, VersionKind};

use crate::naming::V1Naming;
use super::{fingerprint, rename};

pub(crate) const AFFECTED_AFTER: u64 = 1_701_471_618;
pub(crate) const AFFECTED_BEFORE: u64 = 1_730_156_418;
pub(crate) const SMALL_PART: i64 = 8 << 20;
const TIMES: [&str; 2] = ["replica-timestamp", "replication-timestamp"];
const MARKS: [&[u8]; 2] = [b"\xa7PartIdx", b"-Internal-compression\xc4\x15klauspost/compress/s2"];

pub(crate) struct Loaded<'record> {
    pub(crate) kind: VersionKind,
    pub(crate) stamp: u64,
    pub(crate) metadata_version: u64,
    pub(crate) record: &'record [u8],
}

/// The server's repair: the index of a part it covers with a size is cleared when the part is small, and the column
/// goes when all it covers is empty then, whatever follows the covered entries.
pub(crate) fn discard_indexes(parts: &mut Parts) -> bool {
    let sizes = parts.client_sizes.clone().unwrap_or_default();
    let Some(indexes) = parts.indexes.as_mut() else {
        return false;
    };
    let (mut changed, mut covered_empty) = (false, true);
    for (index, size) in indexes.iter_mut().zip(&sizes) {
        if *size <= SMALL_PART && !index.is_empty() {
            index.clear();
            changed = true;
        }
        covered_empty = covered_empty && index.is_empty();
    }
    if changed && covered_empty {
        parts.indexes = None;
    }
    changed
}

/// The text the server itself writes for a time: a leap second keeps the whole count of its fraction.
pub(crate) fn server_utc(value: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(value);
    let time = DateTime::parse_from_rfc3339(&text).ok()?.with_timezone(&Utc);
    let digits = format!("{:09}", time.nanosecond());
    let fraction = digits.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    Some(format!("{}{point}{fraction}Z", time.format("%Y-%m-%dT%H:%M:%S")).into_bytes())
}

pub(crate) fn times(naming: &V1Naming, version: &mut Version) -> bool {
    let Version::DeleteMarker(DeleteMarker {
        system: Some(entries), ..
    }) = version
    else {
        return false;
    };
    let mut found = false;
    for name in TIMES {
        let Some(at) = naming.position(entries, name) else {
            continue;
        };
        found = true;
        if let Some(converted) = server_utc(&entries[at].1) {
            entries[at].1 = converted;
        }
    }
    found
}

/// What the server does to a delete marker of the first forms that carries a replication time when it loads the record: it
/// writes the marker again under the prefix it stores, and reads that as the first form once more when it hashes it. Whether
/// the marker was written again is told by the result.
pub(crate) fn reloaded(naming: &V1Naming, entry: &mut VersionEntry) -> bool {
    if let Version::DeleteMarker(marker) = &mut entry.version {
        let stored = marker.system.iter_mut();
        stored.for_each(|entries| rename::keys(entries, |key| naming.write_spelling(key)));
    }
    let found = times(naming, &mut entry.version);
    if found {
        // the header the server writes with the marker is made from the marker as it is stored
        entry.fingerprint = fingerprint::of(&entry.version);
    }
    rename::decoded(naming, &mut entry.version);
    found
}

pub(crate) fn marked(record: &[u8]) -> bool {
    MARKS
        .iter()
        .all(|mark| record.windows(mark.len()).any(|window| window == *mark))
}

fn indexes(loaded: &Loaded<'_>, version: &mut Version) -> bool {
    let affected = loaded.stamp > AFFECTED_AFTER && loaded.stamp < AFFECTED_BEFORE;
    let applies = loaded.kind == VersionKind::Object && loaded.metadata_version < 3 && affected;
    match version {
        Version::Object(object) if applies && marked(loaded.record) => discard_indexes(&mut object.parts),
        _ => false,
    }
}

pub(crate) fn apply(naming: &V1Naming, loaded: &Loaded<'_>, version: &mut Version) -> bool {
    let timed = loaded.kind == VersionKind::DeleteMarker && loaded.metadata_version < 2;
    (timed && times(naming, version)) || indexes(loaded, version)
}
