use s3lite_msgp as msgp;

use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

const BODY: [&str; 1] = ["V1Obj"];
const OBJECT: [&str; 8] = [
    "Version",
    "Format",
    "Stat",
    "Erasure",
    "Meta",
    "Parts",
    "VersionID",
    "DataDir",
];
const STAT: [&str; 5] = ["Size", "ModTime", "Name", "Dir", "Mode"];
const ERASURE: [&str; 7] = [
    "Algorithm",
    "DataBlocks",
    "ParityBlocks",
    "BlockSize",
    "Index",
    "Distribution",
    "Checksums",
];
const CHECKSUM: [&str; 3] = ["PartNumber", "Algorithm", "Hash"];
const PART: [&str; 8] = ["e", "n", "s", "as", "mt", "i", "crc", "err"];
const RELEASE: &str = "Release";

type Change<'map> = dyn Fn(&[u8], &[u8]) -> Option<Vec<u8>> + 'map;

fn kept(map: &[u8], change: &Change<'_>) -> Vec<u8> {
    let mut cursor = Cursor::new(map);
    let (mut count, mut out) = (0, Vec::new());
    for _ in 0..cursor.map().unwrap_or_default() {
        let pair = cursor.text().ok().zip(cursor.raw().ok());
        if let Some((key, changed)) = pair.and_then(|(key, value)| Some((key, change(key, value)?))) {
            out = msgp::append_string_from_bytes(out, key);
            out.extend_from_slice(&changed);
            count += 1;
        }
    }
    let mut whole = msgp::append_map_header(Vec::new(), count);
    whole.extend_from_slice(&out);
    whole
}

fn known(keys: &[&str], key: &[u8]) -> bool {
    keys.iter().any(|name| name.as_bytes() == key)
}

fn only(map: &[u8], keys: &[&str]) -> Vec<u8> {
    kept(map, &|key, value| known(keys, key).then(|| value.to_vec()))
}

fn each(list: &[u8], keys: &[&str]) -> Vec<u8> {
    let mut cursor = Cursor::new(list);
    let count = cursor.array().unwrap_or_default();
    let head = msgp::append_array_header(Vec::new(), count);
    (0..count).fold(head, |mut out, _| {
        out.extend_from_slice(&only(cursor.raw().unwrap_or_default(), keys));
        out
    })
}

fn erasure(map: &[u8]) -> Vec<u8> {
    kept(map, &|key, value| {
        let changed = match key {
            b"Index" => vec![0],
            b"Checksums" => each(value, &CHECKSUM),
            _ => value.to_vec(),
        };
        known(&ERASURE, key).then_some(changed)
    })
}

fn holds_release(value: &[u8]) -> bool {
    Fields::read(value, &[RELEASE]).is_ok_and(|fields| fields.optional(0).is_some())
}

fn member(key: &[u8], value: &[u8]) -> Option<Vec<u8>> {
    if !known(&OBJECT, key) {
        return holds_release(value).then(|| b"\x81\xa7Release\xa0".to_vec());
    }
    Some(match key {
        b"Stat" => only(value, &STAT),
        b"Erasure" => erasure(value),
        b"Meta" => vec![0x80],
        b"Parts" => each(value, &PART),
        _ => value.to_vec(),
    })
}

pub(crate) fn shared(body: &[u8]) -> Vec<u8> {
    let object = Fields::read(body, &BODY).ok().and_then(|fields| fields.optional(0));
    kept(object.map(|cursor| cursor.rest()).unwrap_or_default(), &member)
}
