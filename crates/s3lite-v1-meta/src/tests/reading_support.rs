//! Records for the reads, spelled out value by value, and the server's answer for them.
use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfo, FileInfoOpts, FileInfoRequest, StorageError, XL_V1_SECTION_MSGP, get_file_info};

use super::support::{PREFIX, now, other_prefix};
use crate::{V1MetadataFormat, V1Naming};

pub const ID_A: [u8; 16] = [0x11; 16];
pub const ID_B: [u8; 16] = [0x22; 16];
pub const DIR: [u8; 16] = [0x77; 16];
pub const TEXT_A: &str = "11111111-1111-1111-1111-111111111111";
pub const TEXT_B: &str = "22222222-2222-2222-2222-222222222222";
pub const UNKNOWN: &str = "99999999-9999-4999-8999-999999999999";
pub const NANOS: i64 = 1_700_000_000_000_000_000;
pub const STAMP: u64 = 1_710_000_000;

/// The naming of a drive of the default profile.
pub fn drive() -> V1MetadataFormat {
    let naming = V1Naming::new(PREFIX, vec![PREFIX.to_string(), other_prefix()])
        .user_metadata_written_as("x-s3lite-meta-")
        .accepting_any_vendor()
        .read_as(PREFIX)
        .legacy_section_named(XL_V1_SECTION_MSGP.get());
    V1MetadataFormat::new(naming, 1000, now)
}

pub fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

pub fn text(value: &str) -> Vec<u8> {
    msgp::append_string(Vec::new(), value)
}

pub fn bin(value: &[u8]) -> Vec<u8> {
    msgp::append_bytes(Vec::new(), value)
}

pub fn number(value: i64) -> Vec<u8> {
    msgp::append_int64(Vec::new(), value)
}

pub fn map(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let head = msgp::append_map_header(Vec::new(), entries.len() as u32);
    entries
        .iter()
        .fold(head, |out, (key, value)| join(&[&out, &text(key), value]))
}

pub fn list(items: &[Vec<u8>]) -> Vec<u8> {
    let head = msgp::append_array_header(Vec::new(), items.len() as u32);
    join(&[&head, &items.concat()])
}

pub fn texts(entries: &[(&str, &str)]) -> Vec<u8> {
    let entries: Vec<(&str, Vec<u8>)> = entries.iter().map(|(key, value)| (*key, text(value))).collect();
    map(&entries)
}

pub fn blobs(entries: &[(&str, &str)]) -> Vec<u8> {
    let entries: Vec<(&str, Vec<u8>)> = entries
        .iter()
        .map(|(key, value)| (*key, bin(value.as_bytes())))
        .collect();
    map(&entries)
}

pub type Fields = Vec<(&'static str, Vec<u8>)>;

/// The fields of an object of two parts.
pub fn object_fields(id: [u8; 16], system: &[(&str, &str)], user: &[(&str, &str)]) -> Fields {
    vec![
        ("ID", bin(&id)),
        ("DDir", bin(&DIR)),
        ("EcAlgo", number(1)),
        ("EcM", number(2)),
        ("EcN", number(2)),
        ("EcBSize", number(1 << 20)),
        ("EcIndex", number(1)),
        ("EcDist", list(&[number(1), number(2), number(3), number(4)])),
        ("CSumAlgo", number(1)),
        ("PartNums", list(&[number(1), number(2)])),
        ("PartETags", list(&[text("one"), text("")])),
        ("PartSizes", list(&[number(5), number(6)])),
        ("PartASizes", list(&[number(7), number(8)])),
        ("PartIdx", list(&[bin(b"i"), bin(b"")])),
        ("Size", number(11)),
        ("MTime", number(NANOS)),
        ("MetaSys", blobs(system)),
        ("MetaUsr", texts(user)),
    ]
}

pub fn body(kind: i64, name: &str, record: Vec<u8>) -> Vec<u8> {
    map(&[("Type", number(kind)), (name, record), ("v", number(STAMP as i64))])
}

pub fn object_body(id: [u8; 16], system: &[(&str, &str)], user: &[(&str, &str)]) -> Vec<u8> {
    body(1, "V2Obj", map(&object_fields(id, system, user)))
}

pub fn marker_body(id: [u8; 16], modified: i64, system: &[(&str, &str)]) -> Vec<u8> {
    let marker = map(&[
        ("ID", bin(&id)),
        ("MTime", number(modified)),
        ("MetaSys", blobs(system)),
    ]);
    body(2, "DelObj", marker)
}

/// A header in the form of the given number.
pub fn header(form: u8, id: [u8; 16], modified: i64, kind: u8, flags: u8) -> Vec<u8> {
    let count = [4, 5, 7][usize::from(form) - 1];
    let mut out = msgp::append_array_header(Vec::new(), count);
    out = join(&[&out, &bin(&id), &number(modified)]);
    if form > 1 {
        out = join(&[&out, &bin(b"sign")]);
    }
    out = msgp::append_uint8(msgp::append_uint8(out, kind), flags);
    if form > 2 {
        out = msgp::append_uint8(msgp::append_uint8(out, 2), 2);
    }
    out
}

pub type Version = (Vec<u8>, Vec<u8>);

pub fn block(headers: u8, bodies: u8, versions: &[Version]) -> Vec<u8> {
    let head = vec![headers, bodies, versions.len() as u8];
    versions
        .iter()
        .fold(head, |out, (head, body)| join(&[&out, &bin(head), &bin(body)]))
}

/// The section of inline data that holds the given names.
pub fn section(names: &[&str]) -> Vec<u8> {
    let head = msgp::append_map_header(vec![1], names.len() as u32);
    names
        .iter()
        .fold(head, |out, name| join(&[&out, &text(name), &bin(name.as_bytes())]))
}

/// A container from before the index: the map of the versions, checked from the second minor form on.
pub fn older(minor: u8, payload: &[u8], section: &[u8]) -> Vec<u8> {
    if minor == 0 {
        return join(&[b"XL2 1   ", payload]);
    }
    let mut out = join(&[b"XL2 \x01\x00", &[minor, 0], &bin(payload)]);
    if minor >= 2 {
        out = msgp::append_uint32(out, xxhash_rust::xxh64::xxh64(payload, 0) as u32);
    }
    join(&[&out, section])
}

pub fn versions_map(bodies: &[Vec<u8>]) -> Vec<u8> {
    map(&[("Other", number(1)), ("Versions", list(bodies))])
}

fn shown(answer: anyhow::Result<FileInfo>) -> Result<serde_json::Value, (String, bool)> {
    answer
        .map(|info| serde_json::to_value(info).unwrap())
        .map_err(|error| (error.to_string(), error.is::<StorageError>()))
}

/// One read by the server and through the port.
pub fn compare(record: &[u8], version_id: &str, free: bool, data: bool, case: &str) {
    let request = FileInfoRequest {
        volume: "photos",
        path: "obj",
        version_id,
        incl_free_vers: free,
        all_parts: true,
    };
    let options = FileInfoOpts {
        incl_free_versions: free,
        data,
    };
    let server = shown(get_file_info(record, "photos", "obj", version_id, options));
    let found = shown(drive().file_info(record, &request, data));
    assert_eq!(found, server, "{case}: id {version_id:?}, free {free}, data {data}");
}

/// Every kind of read of one record.
pub fn agree(record: &[u8], case: &str) {
    for version_id in ["", "null", TEXT_A, TEXT_B, UNKNOWN, "no-identifier"] {
        for (free, data) in [(false, false), (false, true), (true, false), (true, true)] {
            compare(record, version_id, free, data, case);
        }
    }
}

/// The reads a damaged record is judged by.
pub fn agree_damaged(record: &[u8], case: &str) {
    for version_id in ["", TEXT_B] {
        compare(record, version_id, true, true, case);
    }
}

/// Every byte of `payload` changed in turn, and every cut of it.
pub fn damaged(payload: &[u8]) -> impl Iterator<Item = (String, Vec<u8>)> + '_ {
    let replaced = (0..payload.len()).flat_map(move |at| {
        [0x00, 0x01, 0x03, 0x7f, 0x80, 0x90, 0xa1, 0xc0, 0xc1, 0xc4, 0xd3, 0xff].map(|byte| {
            let mut out = payload.to_vec();
            out[at] = byte;
            (format!("byte {at} set to {byte:#x}"), out)
        })
    });
    let cut = (0..payload.len()).map(|length| (format!("cut to {length}"), payload[..length].to_vec()));
    replaced.chain(cut)
}
