use chrono::{DateTime, Timelike, Utc};
use s3lite_stored_model::{DeleteMarker, Parts, Version, VersionKind};

use crate::naming::V1Naming;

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

fn discard_indexes(parts: &mut Parts) -> bool {
    let sizes = parts.client_sizes.iter().flatten();
    let mut changed = false;
    for (index, size) in parts.indexes.iter_mut().flatten().zip(sizes) {
        if *size <= SMALL_PART && !index.is_empty() {
            index.clear();
            changed = true;
        }
    }
    if changed {
        parts.indexes = parts
            .indexes
            .take()
            .filter(|indexes| indexes.iter().any(|index| !index.is_empty()));
    }
    changed
}

fn utc_text(value: &[u8], nanoseconds: fn(u32) -> u32) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(value).ok().filter(|text| text.is_ascii())?;
    let time = DateTime::parse_from_rfc3339(text).ok()?.with_timezone(&Utc);
    let digits = format!("{:09}", nanoseconds(time.nanosecond()));
    let fraction = digits.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    Some(format!("{}{point}{fraction}Z", time.format("%Y-%m-%dT%H:%M:%S")).into_bytes())
}

pub(crate) fn in_utc(value: &[u8]) -> Option<Vec<u8>> {
    utc_text(value, |count| count % 1_000_000_000)
}

/// The text the server itself writes while it loads a record: a leap second keeps the whole count of its fraction.
pub(crate) fn server_utc(value: &[u8]) -> Option<Vec<u8>> {
    utc_text(value, |count| count)
}

pub(crate) fn times(naming: &V1Naming, version: &mut Version) -> bool {
    let Version::DeleteMarker(DeleteMarker { system, .. }) = version else {
        return false;
    };
    let mut found = false;
    let entries = system.iter_mut().flatten();
    for (_, value) in entries.filter(|(key, _)| TIMES.iter().any(|name| naming.is(key, name))) {
        found = true;
        if let Some(converted) = in_utc(value) {
            *value = converted;
        }
    }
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
