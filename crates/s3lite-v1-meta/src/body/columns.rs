use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, Parts};

use super::values::{append_list, append_nullable_list, list, nullable_list};
use crate::wire::cursor::Cursor;

pub(super) struct Columns<'record> {
    pub(super) numbers: Cursor<'record>,
    pub(super) etags: Cursor<'record>,
    pub(super) stored_sizes: Cursor<'record>,
    pub(super) client_sizes: Cursor<'record>,
    pub(super) indexes: Option<Cursor<'record>>,
}

pub(super) fn decode(mut columns: Columns<'_>) -> Result<Parts, MetadataError> {
    let text = |cursor: &mut Cursor<'_>| cursor.text().map(<[u8]>::to_vec);
    let binary = |cursor: &mut Cursor<'_>| cursor.binary().map(<[u8]>::to_vec);
    Ok(Parts {
        numbers: list(&mut columns.numbers, Cursor::int)?,
        etags: nullable_list(&mut columns.etags, text)?,
        stored_sizes: list(&mut columns.stored_sizes, Cursor::int)?,
        client_sizes: nullable_list(&mut columns.client_sizes, Cursor::int)?,
        indexes: columns
            .indexes
            .map(|mut cursor| list(&mut cursor, binary))
            .transpose()?,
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
