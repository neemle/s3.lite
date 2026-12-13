use s3lite_stored_model::{DeleteMarker, Parts, Version};
use s3lite_time::Timestamp;

use crate::naming::V1Naming;

const AFFECTED_AFTER: u64 = 1_701_471_618;
const AFFECTED_BEFORE: u64 = 1_730_156_418;
const SMALL_PART: i64 = 8 << 20;
const TIMES: [&str; 2] = ["replica-timestamp", "replication-timestamp"];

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

fn in_utc(value: &[u8]) -> Option<Vec<u8>> {
    let time = Timestamp::parse_rfc3339(std::str::from_utf8(value).ok()?).ok()?;
    Some(time.to_rfc3339_nano().into_bytes())
}

fn convert_times(naming: &V1Naming, marker: &mut DeleteMarker) -> bool {
    let mut changed = false;
    let entries = marker.system.iter_mut().flatten();
    for (_, value) in entries.filter(|(key, _)| TIMES.iter().any(|name| naming.is(key, name))) {
        if let Some(converted) = in_utc(value).filter(|converted| converted != value) {
            *value = converted;
            changed = true;
        }
    }
    changed
}

pub(crate) fn apply(naming: &V1Naming, version: &mut Version, stamp: u64, metadata_version: u64) -> bool {
    let affected = stamp > AFFECTED_AFTER && stamp < AFFECTED_BEFORE;
    match version {
        Version::Object(object) if metadata_version < 3 && affected => discard_indexes(&mut object.parts),
        Version::DeleteMarker(marker) if metadata_version < 2 => convert_times(naming, marker),
        _ => false,
    }
}
