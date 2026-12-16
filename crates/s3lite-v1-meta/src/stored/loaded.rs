//! What the server changes in a version while it loads it: the times of an old delete marker are turned to UTC, the
//! compression index of small parts written by some releases is dropped, and the version is written again.
use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, StoredVersion};

use super::values::{entries, integer, items, payload, unsigned};
use super::{DELETE_MARKER, FORM, OBJECT, derived};
use crate::body::{self, Field, OBJECT_FIELDS, Value, get, get_mut};
use crate::naming::V1Naming;
use crate::rules::{rename, upgrade};

type Place = (&'static str, &'static [Field], &'static str);

/// The maps of a version that hold metadata keys.
const MAPS: [Place; 4] = [
    ("DelObj", body::MARKER, "MetaSys"),
    ("V2Obj", OBJECT_FIELDS, "MetaSys"),
    ("V2Obj", OBJECT_FIELDS, "MetaUsr"),
    ("V1Obj", body::FIRST_FORM, "Meta"),
];
const TIMES: [&str; 2] = ["replica-timestamp", "replication-timestamp"];

fn map_of<'value>(version: &'value mut Value, at: &Place) -> Option<&'value mut Vec<(Vec<u8>, Value)>> {
    let record = get_mut(version, body::VERSION, at.0)?;
    match get_mut(record, at.1, at.2) {
        Some(Value::Map(entries)) => Some(entries),
        _ => None,
    }
}

fn rekey(version: &mut Value, spelling: impl Fn(&[u8]) -> Option<Vec<u8>>) {
    for at in &MAPS {
        if let Some(entries) = map_of(version, at) {
            rename::keys(entries, &spelling);
        }
    }
}

fn times_in_utc(naming: &V1Naming, version: &mut Value) {
    for (key, value) in map_of(version, &MAPS[0]).into_iter().flatten() {
        if TIMES.iter().any(|name| naming.means(key, name))
            && let Some(converted) = upgrade::in_utc(&payload(value))
        {
            *value = Value::Scalar(msgp::append_bytes(Vec::new(), &converted));
        }
    }
}

/// What every read of a body does to it: the times of an old delete marker are turned to UTC and an object without a
/// single part tag has none.
pub(super) fn normalised(naming: &V1Naming, bodies: u8, version: &mut Value) {
    if unsigned(version, body::VERSION, "Type") == u64::from(DELETE_MARKER) && bodies < 2 {
        times_in_utc(naming, version);
    }
    if let Some(object) = get_mut(version, body::VERSION, "V2Obj") {
        let tags = items(object, OBJECT_FIELDS, "PartETags");
        if tags.iter().all(|tag| payload(tag).is_empty()) {
            body::clear(object, OBJECT_FIELDS, "PartETags");
        }
    }
}

/// The version the server reads out of a body; None when it cannot.
fn read(naming: &V1Naming, bodies: u8, record: &[u8]) -> Option<Value> {
    let (mut version, _) = body::read(record, naming.legacy_section(), None).ok()?;
    normalised(naming, bodies, &mut version);
    rekey(&mut version, |key| naming.read_spelling(key));
    Some(version)
}

fn written(naming: &V1Naming, mut version: Value) -> Result<StoredVersion, MetadataError> {
    rekey(&mut version, |key| naming.write_spelling(key));
    let header = derived::header(naming, &version)?;
    let shape = body::Shape::Record(body::VERSION);
    let body = body::append(Vec::new(), shape, Some(&version), naming.legacy_section());
    Ok(StoredVersion { header, body })
}

/// The marker written again when it carries a replication time.
fn marker_times(naming: &V1Naming, version: Value) -> Result<Option<StoredVersion>, MetadataError> {
    let marker = get(&version, body::VERSION, "DelObj").ok_or(MetadataError::Damaged)?;
    let system = entries(marker, body::MARKER, "MetaSys");
    let timed = system
        .iter()
        .any(|(key, _)| TIMES.iter().any(|name| naming.means(key, name)));
    timed.then(|| written(naming, version)).transpose()
}

/// Drops the index of every small part; whether there was one.
fn discard(object: &mut Value) -> bool {
    let sizes: Vec<i64> = items(object, OBJECT_FIELDS, "PartASizes")
        .iter()
        .map(|size| integer(&payload_of_number(size)))
        .collect();
    let empty = Value::Scalar(msgp::append_bytes(Vec::new(), &[]));
    let (mut changed, mut cleared) = (false, true);
    let indexes = match get_mut(object, OBJECT_FIELDS, "PartIdx") {
        Some(Value::Array(indexes)) => indexes.as_mut_slice(),
        _ => &mut [],
    };
    for (index, size) in indexes.iter_mut().zip(sizes) {
        if size <= upgrade::SMALL_PART && *index != empty {
            *index = empty.clone();
            changed = true;
        }
        cleared = cleared && *index == empty;
    }
    if changed && cleared {
        body::clear(object, OBJECT_FIELDS, "PartIdx");
    }
    changed
}

fn payload_of_number(value: &Value) -> Vec<u8> {
    match value {
        Value::Scalar(found) => found.clone(),
        _ => Vec::new(),
    }
}

/// The object written again when a part of it lost its index.
fn part_index(naming: &V1Naming, mut version: Value) -> Result<Option<StoredVersion>, MetadataError> {
    let stamp = unsigned(&version, body::VERSION, "v");
    let affected = stamp > upgrade::AFFECTED_AFTER && stamp < upgrade::AFFECTED_BEFORE;
    let object = get_mut(&mut version, body::VERSION, "V2Obj").filter(|_| affected);
    let changed = object.is_some_and(discard);
    changed.then(|| written(naming, version)).transpose()
}

/// The version as the server holds it after loading it from an indexed record with bodies of the given form.
pub(super) fn indexed(naming: &V1Naming, bodies: u8, stored: StoredVersion) -> Result<StoredVersion, MetadataError> {
    let kind = stored.header.kind;
    let mut current = stored;
    if bodies < FORM && kind == OBJECT && upgrade::marked(&current.body) {
        let found = read(naming, bodies, &current.body);
        let fixed = found.map(|version| part_index(naming, version)).transpose()?;
        current = fixed.flatten().unwrap_or(current);
    }
    if bodies < 2 && kind == DELETE_MARKER {
        let found = read(naming, bodies, &current.body);
        let fixed = found.map(|version| marker_times(naming, version)).transpose()?;
        current = fixed.flatten().unwrap_or(current);
    }
    Ok(current)
}
