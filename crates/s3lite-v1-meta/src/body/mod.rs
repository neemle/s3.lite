mod accepted;
mod columns;
pub(crate) mod legacy;
mod marker;
pub(crate) mod object;
mod tree;
mod values;

use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, ObjectVersion, Version};

use crate::rules::rank::kind_code;
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

pub(crate) use accepted::{
    ERASURE, FIRST_FORM, Field, MARKER, NO_TIME, OBJECT as OBJECT_FIELDS, SECTION, STAT, Shape, VERSION,
};
pub(crate) use marker::append as append_marker;
pub(crate) use tree::{Value, append, check, clear, get, get_mut, read};

const OBJECT: u8 = 1;
const DELETE_MARKER: u8 = 2;
const LEGACY: u8 = 3;
const KEYS: [&str; 5] = ["Type", "V1Obj", "V2Obj", "DelObj", "v"];
const EMPTY_MAP: &[u8] = &[0x80];

pub(crate) fn decode(record: &[u8]) -> Result<(Version, u64), MetadataError> {
    decoded_with(record, object::decode)
}

/// The version a body holds, without the guards that a version is held to when it is written: a record that was written
/// before a guard was there is still a record, and what only reads the version out of it (a delete) must not need them.
pub(crate) fn decode_unchecked(record: &[u8]) -> Result<(Version, u64), MetadataError> {
    decoded_with(record, object::decode_unchecked)
}

/// The map of the object a body of that type holds. A body that has none is no object with every field zero: its type says
/// what it was meant to be, and nothing is there to be read.
fn carried<'record>(fields: &Fields<'record, 5>) -> Result<&'record [u8], MetadataError> {
    fields
        .optional(2)
        .map(|cursor| cursor.rest())
        .ok_or(MetadataError::Invalid("coding algorithm"))
}

fn decoded_with(
    record: &[u8],
    object_of: fn(&[u8]) -> Result<ObjectVersion, MetadataError>,
) -> Result<(Version, u64), MetadataError> {
    let fields = Fields::read(record, &KEYS)?;
    let section = |slot: usize| fields.optional(slot).map_or(EMPTY_MAP, |cursor| cursor.rest());
    let version = match fields.read_or_zero(0, Cursor::byte)? {
        OBJECT => Version::Object(Box::new(object_of(carried(&fields)?)?)),
        DELETE_MARKER => Version::DeleteMarker(marker::decode(section(3))?),
        LEGACY => Version::Legacy(Box::new(legacy::decode(section(1), record)?)),
        _ => return Err(MetadataError::Corrupt("type")),
    };
    Ok((version, fields.read_or_zero(4, Cursor::uint)?))
}

/// The body of a version of the first form that holds `section`, the object of the vendor that wrote it, as it is.
pub(crate) fn legacy_body(section: &[u8]) -> Vec<u8> {
    let out = msgp::append_map_header(Vec::new(), 2);
    let out = msgp::append_uint8(msgp::append_string(out, "Type"), LEGACY);
    let mut out = msgp::append_string(out, "V1Obj");
    out.extend_from_slice(section);
    out
}

pub(crate) fn encode(version: &Version, writer_stamp: u64) -> Vec<u8> {
    let out = msgp::append_map_header(Vec::new(), 3);
    let out = msgp::append_uint8(msgp::append_string(out, "Type"), kind_code(version.kind()));
    let out = match version {
        Version::Object(value) => object::append(msgp::append_string(out, "V2Obj"), value),
        Version::DeleteMarker(value) => append_marker(msgp::append_string(out, "DelObj"), value),
        Version::Legacy(value) => return value.body.clone(),
        Version::Unreadable(value) => return value.body.clone(),
    };
    msgp::append_uint64(msgp::append_string(out, "v"), writer_stamp)
}

/// The id the body of a version of the first form names itself by (its `VersionID`), as the text it was written in; empty
/// where it names none. A reader of the shard of such a version asks for it by that text.
pub(crate) fn legacy_version_id(record: &[u8]) -> Vec<u8> {
    Fields::read(record, &KEYS)
        .ok()
        .and_then(|fields| legacy::version_id(fields.optional(1).map_or(EMPTY_MAP, |cursor| cursor.rest())))
        .unwrap_or_default()
}
