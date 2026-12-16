mod columns;
pub(crate) mod legacy;
mod marker;
pub(crate) mod object;
mod values;

use s3lite_msgp as msgp;
use s3lite_stored_model::{DataDirId, MetadataError, Version, VersionId};

use crate::rules::rank::kind_code;
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

pub(crate) use marker::append as append_marker;

const OBJECT: u8 = 1;
const DELETE_MARKER: u8 = 2;
const LEGACY: u8 = 3;
const KEYS: [&str; 5] = ["Type", "V1Obj", "V2Obj", "DelObj", "v"];
const EMPTY_MAP: &[u8] = &[0x80];

pub(crate) fn decode(record: &[u8]) -> Result<(Version, u64), MetadataError> {
    let fields = Fields::read(record, &KEYS)?;
    let section = |slot: usize| fields.optional(slot).map_or(EMPTY_MAP, |cursor| cursor.rest());
    let version = match fields.read_or_zero(0, Cursor::byte)? {
        OBJECT => Version::Object(Box::new(object::decode(section(2))?)),
        DELETE_MARKER => Version::DeleteMarker(marker::decode(section(3))?),
        LEGACY => Version::Legacy(Box::new(legacy::decode(section(1), record)?)),
        _ => return Err(MetadataError::Corrupt("type")),
    };
    Ok((version, fields.read_or_zero(4, Cursor::uint)?))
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

/// The version and data directory ids an object body names, whatever its other values are.
pub(crate) fn object_names(record: &[u8]) -> Result<(VersionId, DataDirId), MetadataError> {
    let fields = Fields::read(record, &KEYS)?;
    let section = fields.optional(2).ok_or(MetadataError::Corrupt("type"))?;
    object::names(section.rest())
}
