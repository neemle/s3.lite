use s3lite_msgp as msgp;
use s3lite_stored_model::{InlineData, MetadataError};

use super::cursor::Cursor;

const FORM: u8 = 1;

fn entry(cursor: &mut Cursor<'_>) -> Result<InlineData, MetadataError> {
    let key = cursor.text()?.to_vec();
    Ok(InlineData {
        key,
        shard: cursor.binary()?.to_vec(),
    })
}

pub(super) fn decode(section: &[u8]) -> Result<Vec<InlineData>, MetadataError> {
    let Some((&form, map)) = section.split_first() else {
        return Ok(Vec::new());
    };
    if form != FORM {
        return Err(MetadataError::NewerForm);
    }
    let mut cursor = Cursor::new(map);
    let count = cursor.map().unwrap_or(0);
    Ok((0..count).map_while(|_| entry(&mut cursor).ok()).collect())
}

pub(super) fn append(mut out: Vec<u8>, inline: &[InlineData]) -> Vec<u8> {
    if inline.is_empty() {
        return out;
    }
    out.push(FORM);
    let out = msgp::append_map_header(out, inline.len() as u32);
    inline.iter().fold(out, |out, item| {
        msgp::append_bytes(msgp::append_string_from_bytes(out, &item.key), &item.shard)
    })
}
