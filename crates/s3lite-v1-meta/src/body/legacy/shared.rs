use s3lite_msgp as msgp;

use super::{TIME_HEAD, time_of};
use crate::body::values::{append_entries, entries};
use crate::wire::cursor::Cursor;
use crate::wire::fields::Fields;

enum Shape {
    Text,
    Binary,
    Int,
    Uint,
    Flag,
    Time,
    Zero,
    Nothing,
    TextMap,
    List(&'static Shape),
    Record(&'static [Field]),
}

type Field = (&'static str, Shape);
type Pairs<'record> = Vec<(&'record [u8], &'record [u8])>;

const STAT: Shape = Shape::Record(&[
    ("Size", Shape::Int),
    ("ModTime", Shape::Time),
    ("Name", Shape::Text),
    ("Dir", Shape::Flag),
    ("Mode", Shape::Uint),
]);
const CHECKSUM: Shape = Shape::Record(&[
    ("PartNumber", Shape::Int),
    ("Algorithm", Shape::Uint),
    ("Hash", Shape::Binary),
]);
const ERASURE: Shape = Shape::Record(&[
    ("Algorithm", Shape::Text),
    ("DataBlocks", Shape::Int),
    ("ParityBlocks", Shape::Int),
    ("BlockSize", Shape::Int),
    ("Index", Shape::Zero),
    ("Distribution", Shape::List(&Shape::Int)),
    ("Checksums", Shape::List(&CHECKSUM)),
]);
const PART: Shape = Shape::Record(&[
    ("e", Shape::Text),
    ("n", Shape::Int),
    ("s", Shape::Int),
    ("as", Shape::Int),
    ("mt", Shape::Time),
    ("i", Shape::Binary),
    ("crc", Shape::TextMap),
    ("err", Shape::Text),
]);
const HEAD: [Field; 4] = [
    ("Version", Shape::Text),
    ("Format", Shape::Text),
    ("Stat", STAT),
    ("Erasure", ERASURE),
];
const TAIL: [Field; 4] = [
    ("Meta", Shape::Nothing),
    ("Parts", Shape::List(&PART)),
    ("VersionID", Shape::Text),
    ("DataDir", Shape::Text),
];
const OPTIONAL: [&str; 3] = ["i", "crc", "err"];
const EMPTY: [&[u8]; 3] = [b"\xc4\x00", b"\x80", b"\xa0"];
const BODY: [&str; 1] = ["V1Obj"];
const RELEASE: &str = "Release";

fn pairs(map: &[u8]) -> Pairs<'_> {
    let mut cursor = Cursor::new(map);
    let count = cursor.map().unwrap_or_default();
    (0..count)
        .map_while(|_| cursor.text().ok().zip(cursor.raw().ok()))
        .collect()
}

fn last<'record>(found: &Pairs<'record>, name: &str) -> &'record [u8] {
    let named = found.iter().rev().find(|(key, _)| *key == name.as_bytes());
    named.map(|(_, value)| *value).unwrap_or_default()
}

fn time(out: Vec<u8>, value: &[u8]) -> Vec<u8> {
    let time = time_of(value).unwrap_or_default();
    [
        &out[..],
        &TIME_HEAD,
        &time.seconds.to_be_bytes(),
        &time.nanos.to_be_bytes(),
    ]
    .concat()
}

fn list(out: Vec<u8>, item: &Shape, value: &[u8]) -> Vec<u8> {
    let mut cursor = Cursor::new(value);
    let count = cursor.array().unwrap_or_default();
    let head = msgp::append_array_header(out, count);
    (0..count).fold(head, |out, _| canonical(out, item, cursor.raw().unwrap_or_default()))
}

fn record_fields(fields: &[Field], found: &Pairs<'_>) -> (u32, Vec<u8>) {
    fields.iter().fold((0, Vec::new()), |(count, out), (name, shape)| {
        let value = canonical(Vec::new(), shape, last(found, name));
        if OPTIONAL.contains(name) && EMPTY.contains(&value.as_slice()) {
            return (count, out);
        }
        (count + 1, [msgp::append_string(out, name), value].concat())
    })
}

fn record(out: Vec<u8>, fields: &[Field], value: &[u8]) -> Vec<u8> {
    let (count, body) = record_fields(fields, &pairs(value));
    [msgp::append_map_header(out, count), body].concat()
}

fn text_map(out: Vec<u8>, value: &[u8]) -> Vec<u8> {
    let found = entries(&mut Cursor::new(value), Cursor::text).unwrap_or_default();
    append_entries(out, Some(&found), msgp::append_string_from_bytes)
}

fn canonical(out: Vec<u8>, shape: &Shape, value: &[u8]) -> Vec<u8> {
    let mut cursor = Cursor::new(value);
    match shape {
        Shape::Text => msgp::append_string_from_bytes(out, cursor.text().unwrap_or_default()),
        Shape::Binary => msgp::append_bytes(out, cursor.binary().unwrap_or_default()),
        Shape::Int => msgp::append_int64(out, cursor.int().unwrap_or_default()),
        Shape::Uint => msgp::append_uint64(out, cursor.uint().unwrap_or_default()),
        Shape::Flag => msgp::append_bool(out, value == [0xc3]),
        Shape::Time => time(out, value),
        Shape::Zero => msgp::append_uint8(out, 0),
        Shape::Nothing => msgp::append_map_header(out, 0),
        Shape::TextMap => text_map(out, value),
        Shape::List(item) => list(out, item, value),
        Shape::Record(fields) => record(out, fields, value),
    }
}

fn holds_release(value: &[u8]) -> bool {
    pairs(value).iter().any(|(key, _)| *key == RELEASE.as_bytes())
}

fn release(found: &Pairs<'_>) -> (u32, Vec<u8>) {
    let known = |key: &[u8]| HEAD.iter().chain(&TAIL).any(|(name, _)| name.as_bytes() == key);
    let holder = found
        .iter()
        .rev()
        .find(|(key, value)| !known(key) && holds_release(value));
    holder.map_or((0, Vec::new()), |(key, _)| {
        let name = msgp::append_string_from_bytes(Vec::new(), key);
        (1, [name, b"\x81\xa7Release\xa0".to_vec()].concat())
    })
}

pub(crate) fn shared(body: &[u8]) -> Vec<u8> {
    let object = Fields::read(body, &BODY).ok().and_then(|fields| fields.optional(0));
    let found = pairs(object.map(|cursor| cursor.rest()).unwrap_or_default());
    let parts = [
        record_fields(&HEAD, &found),
        release(&found),
        record_fields(&TAIL, &found),
    ];
    let count = parts.iter().map(|(count, _)| count).sum();
    let bodies = parts.into_iter().flat_map(|(_, body)| body);
    msgp::append_map_header(Vec::new(), count)
        .into_iter()
        .chain(bodies)
        .collect()
}
