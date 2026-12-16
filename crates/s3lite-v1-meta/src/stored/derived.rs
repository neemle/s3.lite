//! The header the server derives from the values of a version: its identifier, time, signature and flags.
use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, StoredHeader};
use xxhash_rust::xxh64::xxh64;

use super::values::{entries, identifier, items, number, payload, scalar, unsigned};
use super::{DELETE_MARKER, LEGACY, OBJECT};
use crate::body::{self, Field, OBJECT_FIELDS, Shape, Value, get, get_mut};
use crate::naming::V1Naming;
use crate::rules::fingerprint::{BINARY_SEED, TEXT_SEED, entries_digest, folded};
use crate::rules::flags::restores_until;

const FREE_VERSION: u8 = 1;
const DATA_DIRECTORY: u8 = 2;
const INLINE_DATA: u8 = 4;
const UNKNOWN_SIGNATURE: [u8; 4] = *b"err\0";

fn marks(naming: &V1Naming, record: &Value, fields: &[Field], name: &str) -> Option<Vec<u8>> {
    let system = entries(record, fields, "MetaSys");
    let found = system.into_iter().find(|(key, _)| naming.means(key, name));
    found.map(|(_, value)| value)
}

fn restored(object: &Value) -> bool {
    let user = entries(object, OBJECT_FIELDS, "MetaUsr");
    let found = user.iter().find(|(key, _)| key == b"x-amz-restore");
    let until = found.and_then(|(_, value)| restores_until(value));
    until.is_some_and(|until| until > chrono::Utc::now().naive_utc())
}

fn object_flags(naming: &V1Naming, object: &Value) -> u8 {
    let status = marks(naming, object, OBJECT_FIELDS, "transition-status");
    let on_drive = status.as_deref() != Some(b"complete") || restored(object);
    let inline = marks(naming, object, OBJECT_FIELDS, "inline-data").is_some();
    let drive = if on_drive { DATA_DIRECTORY } else { 0 };
    drive | if inline { INLINE_DATA } else { 0 }
}

fn digest(crc: u64, record: &Value, shape: Shape, section: &str) -> [u8; 4] {
    let encoded = body::append(Vec::new(), shape, Some(record), section);
    folded(crc ^ xxh64(&encoded, 0))
}

fn object_signature(object: &Value) -> [u8; 4] {
    let user = entries_digest(TEXT_SEED, Some(&entries(object, OBJECT_FIELDS, "MetaUsr")));
    let system = entries_digest(BINARY_SEED, Some(&entries(object, OBJECT_FIELDS, "MetaSys")));
    let mut shared = object.clone();
    let tags = items(&shared, OBJECT_FIELDS, "PartETags");
    if tags.iter().all(|tag| payload(tag).is_empty()) {
        body::clear(&mut shared, OBJECT_FIELDS, "PartETags");
    }
    if items(&shared, OBJECT_FIELDS, "PartASizes").is_empty() {
        body::clear(&mut shared, OBJECT_FIELDS, "PartASizes");
    }
    for varying in ["EcIndex", "MetaSys", "MetaUsr"] {
        body::clear(&mut shared, OBJECT_FIELDS, varying);
    }
    digest(user ^ system, &shared, Shape::Record(OBJECT_FIELDS), "")
}

fn marker_signature(marker: &Value) -> [u8; 4] {
    let system = entries_digest(BINARY_SEED, Some(&entries(marker, body::MARKER, "MetaSys")));
    let mut bare = marker.clone();
    body::clear(&mut bare, body::MARKER, "MetaSys");
    digest(system, &bare, Shape::Record(body::MARKER), "")
}

fn first_form_signature(object: &Value, section: &str) -> [u8; 4] {
    let meta = entries_digest(TEXT_SEED, Some(&entries(object, body::FIRST_FORM, "Meta")));
    let mut shared = object.clone();
    if let Some(erasure) = get_mut(&mut shared, body::FIRST_FORM, "Erasure") {
        body::clear(erasure, body::ERASURE, "Index");
    }
    for varying in ["Meta", body::SECTION] {
        body::clear(&mut shared, body::FIRST_FORM, varying);
    }
    digest(meta, &shared, Shape::Record(body::FIRST_FORM), section)
}

/// The record of the given name; the server does not survive a version without the one its type asks for.
fn record_of<'value>(version: &'value Value, name: &str) -> Result<&'value Value, MetadataError> {
    get(version, body::VERSION, name).ok_or(MetadataError::Damaged)
}

fn nanoseconds(time: &[u8]) -> i64 {
    let read = msgp::read_wire_time_bytes(time);
    read.map(|(time, _)| time.unix_nanos()).unwrap_or_default()
}

fn modified_first_form(object: &Value) -> i64 {
    let stat = get(object, body::FIRST_FORM, "Stat");
    let time = stat.map_or(&[][..], |stat| scalar(stat, body::STAT, "ModTime"));
    nanoseconds(if time.is_empty() { body::NO_TIME } else { time })
}

fn of_object(naming: &V1Naming, object: &Value, header: &mut StoredHeader) {
    header.id = identifier(object, OBJECT_FIELDS, "ID");
    header.modified_ns = number(object, OBJECT_FIELDS, "MTime");
    header.signature = object_signature(object);
    header.flags = object_flags(naming, object);
    header.parity = number(object, OBJECT_FIELDS, "EcN") as u8;
    header.data = number(object, OBJECT_FIELDS, "EcM") as u8;
}

fn of_marker(naming: &V1Naming, marker: &Value, header: &mut StoredHeader) {
    header.id = identifier(marker, body::MARKER, "ID");
    header.modified_ns = number(marker, body::MARKER, "MTime");
    header.signature = marker_signature(marker);
    let free = marks(naming, marker, body::MARKER, "free-version").is_some();
    header.flags = if free { FREE_VERSION } else { 0 };
}

pub(super) fn header(naming: &V1Naming, version: &Value) -> Result<StoredHeader, MetadataError> {
    let mut header = StoredHeader {
        kind: unsigned(version, body::VERSION, "Type") as u8,
        ..StoredHeader::default()
    };
    match header.kind {
        OBJECT => of_object(naming, record_of(version, "V2Obj")?, &mut header),
        DELETE_MARKER => of_marker(naming, record_of(version, "DelObj")?, &mut header),
        LEGACY => {
            let object = record_of(version, "V1Obj")?;
            header.modified_ns = modified_first_form(object);
            header.signature = first_form_signature(object, naming.legacy_section());
        }
        _ => {
            header.signature = UNKNOWN_SIGNATURE;
            header.modified_ns = nanoseconds(body::NO_TIME);
        }
    }
    Ok(header)
}
