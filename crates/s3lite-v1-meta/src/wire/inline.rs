use s3lite_msgp as msgp;
use s3lite_stored_model::InlineData;

use super::cursor::Cursor;

const FORM: u8 = 1;

fn entry(cursor: &mut Cursor<'_>) -> Option<InlineData> {
    let key = cursor.text().ok().filter(|key| !key.is_empty())?.to_vec();
    Some(InlineData {
        key,
        shard: cursor.binary().ok()?.to_vec(),
    })
}

pub(super) fn decode(section: &[u8]) -> (Vec<InlineData>, Vec<u8>) {
    let Some((&FORM, map)) = section.split_first() else {
        return (Vec::new(), Vec::new());
    };
    let mut cursor = Cursor::new(map);
    let Ok(count) = cursor.map() else {
        return (Vec::new(), Vec::new());
    };
    let entries: Vec<InlineData> = (0..count).map_while(|_| entry(&mut cursor)).collect();
    let whole = entries.len() == count as usize;
    let tail = if whole { cursor.rest().to_vec() } else { Vec::new() };
    (entries, tail)
}

pub(super) fn append(mut out: Vec<u8>, inline: &[InlineData], tail: &[u8]) -> Vec<u8> {
    if inline.is_empty() && tail.is_empty() {
        return out;
    }
    out.push(FORM);
    let out = msgp::append_map_header(out, inline.len() as u32);
    let mut out = inline.iter().fold(out, |out, item| {
        msgp::append_bytes(msgp::append_string_from_bytes(out, &item.key), &item.shard)
    });
    out.extend_from_slice(tail);
    out
}
