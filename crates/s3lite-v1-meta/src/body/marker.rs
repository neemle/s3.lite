use s3lite_msgp as msgp;
use s3lite_stored_model::{DeleteMarker, MetadataError, VersionId};

use super::values::{append_entries, nullable_entries};
use crate::rules::validity;
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

const KEYS: [&str; 3] = ["ID", "MTime", "MetaSys"];

pub(super) fn decode(record: &[u8]) -> Result<DeleteMarker, MetadataError> {
    let map = Fields::read(record, &KEYS)?;
    let system = map
        .optional(2)
        .map(|mut cursor| nullable_entries(&mut cursor, Cursor::binary));
    let marker = DeleteMarker {
        id: VersionId(map.required(0)?.fixed()?),
        modified_ns: map.required(1)?.int()?,
        system: system.transpose()?.flatten(),
    };
    validity::modified(marker.modified_ns)?;
    Ok(marker)
}

pub(crate) fn append(out: Vec<u8>, marker: &DeleteMarker) -> Vec<u8> {
    let out = msgp::append_map_header(out, 2 + u32::from(marker.system.is_some()));
    let out = msgp::append_bytes(msgp::append_string(out, "ID"), &marker.id.0);
    let out = msgp::append_int64(msgp::append_string(out, "MTime"), marker.modified_ns);
    match &marker.system {
        Some(system) => append_entries(msgp::append_string(out, "MetaSys"), Some(system), msgp::append_bytes),
        None => out,
    }
}
