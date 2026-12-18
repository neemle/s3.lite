//! Version bodies no server writes, spelled out value by value: the encoding of each key is the caller's, a key
//! or a record can stand twice.
use s3lite_msgp as msgp;

/// The string forms a key can take: the shortest, `str8`, `str16` and `bin8`.
pub(super) const FORMS: [u8; 4] = [0, 0xd9, 0xda, 0xc4];

pub(super) fn key(form: u8, name: &str) -> Vec<u8> {
    let length = name.len() as u8;
    let lead = match form {
        0 => return msgp::append_string(Vec::new(), name),
        0xda => vec![form, 0, length],
        _ => vec![form, length],
    };
    [lead, name.as_bytes().to_vec()].concat()
}

pub(super) type Entry<'a> = (&'a str, Vec<u8>);

/// A map with its keys in the form `form` names for each.
pub(super) fn map_as(form: impl Fn(&str) -> u8, entries: &[Entry<'_>]) -> Vec<u8> {
    let out = msgp::append_map_header(Vec::new(), entries.len() as u32);
    entries.iter().fold(out, |out, (name, value)| {
        [out, key(form(name), name), value.clone()].concat()
    })
}

pub(super) fn map(entries: &[Entry<'_>]) -> Vec<u8> {
    map_as(|_| 0, entries)
}

pub(super) fn list(items: &[Vec<u8>]) -> Vec<u8> {
    let out = msgp::append_array_header(Vec::new(), items.len() as u32);
    [out, items.concat()].concat()
}

pub(super) fn number(value: i64) -> Vec<u8> {
    msgp::append_int64(Vec::new(), value)
}

pub(super) fn text(value: &str) -> Vec<u8> {
    msgp::append_string(Vec::new(), value)
}

pub(super) fn bin(value: &[u8]) -> Vec<u8> {
    msgp::append_bytes(Vec::new(), value)
}

pub(super) fn nil() -> Vec<u8> {
    msgp::append_nil(Vec::new())
}

/// `depth` arrays of one item, or maps of one entry, around a nil.
pub(super) fn nested(depth: usize, maps: bool) -> Vec<u8> {
    let level: &[u8] = if maps { &[0x81, 0xa1, b'k'] } else { &[0x91] };
    [level.repeat(depth), nil()].concat()
}

pub(super) fn uuid(value: &str) -> Vec<u8> {
    bin(uuid::Uuid::parse_str(value).unwrap().as_bytes())
}
