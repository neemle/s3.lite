mod columns;
mod marker;
pub(crate) mod object;
mod values;

use s3lite_msgp as msgp;
use s3lite_stored_model::{LegacyObject, LegacyVersion, MetadataError, Version, VersionEntry, VersionId};

use crate::wire::fields::Fields;

pub(crate) use marker::append as append_marker;

const OBJECT: u8 = 1;
const DELETE_MARKER: u8 = 2;
const LEGACY: u8 = 3;
const KEYS: [&str; 5] = ["Type", "V1Obj", "V2Obj", "DelObj", "v"];

pub(crate) fn kind_of(version: &Version) -> u8 {
    match version {
        Version::Object(_) => OBJECT,
        Version::DeleteMarker(_) => DELETE_MARKER,
        Version::Legacy(_) => LEGACY,
        Version::Unreadable(_) => LEGACY,
    }
}

fn legacy(record: &[u8], id: &[u8; 16], modified_ns: i64) -> Version {
    let (id, object, body) = (VersionId(*id), LegacyObject::default(), record.to_vec());
    Version::Legacy(Box::new(LegacyVersion { id, modified_ns, object, body }))
}

pub(crate) fn decode(record: &[u8], id: &[u8; 16], modified_ns: i64) -> Result<(Version, u64), MetadataError> {
    let fields = Fields::read(record, &KEYS)?;
    let version = match fields.required(0)?.byte()? {
        OBJECT => Version::Object(Box::new(object::decode(fields.required(2)?.rest())?)),
        DELETE_MARKER => Version::DeleteMarker(marker::decode(fields.required(3)?.rest())?),
        LEGACY => fields.required(1).map(|_| legacy(record, id, modified_ns))?,
        _ => return Err(MetadataError::Corrupt("type")),
    };
    Ok((version, fields.required(4)?.uint()?))
}

pub(crate) fn encode(entry: &VersionEntry) -> Vec<u8> {
    let kind = kind_of(&entry.version);
    let out = msgp::append_map_header(Vec::new(), 3);
    let out = msgp::append_uint8(msgp::append_string(out, "Type"), kind);
    let out = match &entry.version {
        Version::Object(value) => object::append(msgp::append_string(out, "V2Obj"), value),
        Version::DeleteMarker(value) => append_marker(msgp::append_string(out, "DelObj"), value),
        Version::Legacy(value) => return value.body.clone(),
        Version::Unreadable(value) => return value.body.clone(),
    };
    msgp::append_uint64(msgp::append_string(out, "v"), entry.writer_stamp)
}
