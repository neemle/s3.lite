use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, Parts};

use super::object::Map;
use super::values::{append_list, append_nullable_list, list, nullable_list};
use crate::wire::cursor::Cursor;

pub(super) fn decode(map: &Map<'_>) -> Result<Parts, MetadataError> {
    let text = |cursor: &mut Cursor<'_>| cursor.text().map(<[u8]>::to_vec);
    let binary = |cursor: &mut Cursor<'_>| cursor.binary().map(<[u8]>::to_vec);
    let indexes = map.optional(13).map(|mut cursor| list(&mut cursor, binary));
    Ok(Parts {
        numbers: map.read_or_zero(9, |cursor| list(cursor, Cursor::int))?,
        etags: map.read_or_zero(10, |cursor| nullable_list(cursor, text))?,
        stored_sizes: map.read_or_zero(11, |cursor| list(cursor, Cursor::int))?,
        client_sizes: map.read_or_zero(12, |cursor| nullable_list(cursor, Cursor::int))?,
        indexes: indexes.transpose()?,
    })
}

fn append_int(out: Vec<u8>, value: &i64) -> Vec<u8> {
    msgp::append_int64(out, *value)
}

pub(super) fn append(out: Vec<u8>, parts: &Parts) -> Vec<u8> {
    let out = append_list(msgp::append_string(out, "PartNums"), &parts.numbers, append_int);
    let out = append_nullable_list(
        msgp::append_string(out, "PartETags"),
        parts.etags.as_ref(),
        |out, etag| msgp::append_string_from_bytes(out, etag),
    );
    let out = append_list(msgp::append_string(out, "PartSizes"), &parts.stored_sizes, append_int);
    let out = append_nullable_list(
        msgp::append_string(out, "PartASizes"),
        parts.client_sizes.as_ref(),
        append_int,
    );
    match &parts.indexes {
        Some(indexes) => append_list(msgp::append_string(out, "PartIdx"), indexes, |out, index| {
            msgp::append_bytes(out, index)
        }),
        None => out,
    }
}
