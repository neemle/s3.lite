//! Older containers and older bodies, loaded into what the server holds. That this is exactly what the server's own
//! loader holds is checked next to that loader; here each rule is pinned on its own.
use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MetadataError, StoredRecord, StoredVersion};

use super::support::codec;

const PREFIX: &str = "x-s3lite-internal-";

/// An encoded value.
pub(super) enum Item<'a> {
    Int(i64),
    Text(&'a str),
    Bin(&'a [u8]),
    Nil,
    List(Vec<Item<'a>>),
    Map(Vec<(&'a str, Item<'a>)>),
}

use Item::{Bin, Int, List, Map, Nil, Text};

fn put(out: Vec<u8>, item: &Item<'_>) -> Vec<u8> {
    match item {
        Int(value) => msgp::append_int64(out, *value),
        Text(value) => msgp::append_string(out, value),
        Bin(value) => msgp::append_bytes(out, value),
        Nil => msgp::append_nil(out),
        List(items) => items
            .iter()
            .fold(msgp::append_array_header(out, items.len() as u32), put),
        Map(entries) => {
            let start = msgp::append_map_header(out, entries.len() as u32);
            entries
                .iter()
                .fold(start, |out, (key, value)| put(msgp::append_string(out, key), value))
        }
    }
}

pub(super) fn encoded(item: &Item<'_>) -> Vec<u8> {
    put(Vec::new(), item)
}

pub(super) fn version<'a>(kind: i64, name: &'a str, record: Item<'a>) -> Item<'a> {
    Map(vec![("Type", Int(kind)), (name, record)])
}

fn payload(versions: Vec<Item<'_>>) -> Vec<u8> {
    encoded(&Map(vec![("Other", Int(1)), ("Versions", List(versions))]))
}

/// The first container, without a checksum.
fn first(payload: &[u8]) -> Vec<u8> {
    [&b"XL2 1   "[..], payload].concat()
}

fn wrapped(minor: u8, payload: &[u8], section: &[u8]) -> Vec<u8> {
    let mut out = vec![b'X', b'L', b'2', b' ', 1, 0, minor, 0];
    out = msgp::append_bytes(out, payload);
    if minor >= 2 {
        out = msgp::append_uint32(out, xxhash_rust::xxh64::xxh64(payload, 0) as u32);
    }
    out.extend_from_slice(section);
    out
}

fn read(record: &[u8]) -> StoredRecord {
    codec().read_stored(record).unwrap()
}

fn refusal(record: &[u8]) -> String {
    codec().read_stored(record).unwrap_err().to_string()
}

fn loaded(versions: Vec<Item<'_>>) -> Vec<StoredVersion> {
    read(&first(&payload(versions))).versions
}

#[test]
fn every_older_container_holds_the_bytes_of_its_versions() {
    let body = encoded(&version(9, "V2Obj", Nil));
    let held = payload(vec![version(9, "V2Obj", Nil)]);
    let inline = [1, 0x80];
    let records = [
        first(&held),
        [&b"XL2 \x01\x00\x00\x00"[..], &held].concat(),
        wrapped(1, &held, &inline),
        wrapped(2, &held, &inline),
    ];
    for record in records {
        assert_eq!(read(&record).versions[0].body, body, "{record:?}");
    }
    assert_eq!(read(&wrapped(2, &held, &inline)).inline, inline);
    assert!(read(&wrapped(1, &held, &[2])).inline.is_empty());
}

#[test]
fn a_damaged_older_container_is_refused_as_the_server_refuses_it() {
    let held = payload(Vec::new());
    assert_eq!(refusal(b"XL2 \x01\x00\x01\x00"), "xlMetaV2.Load xlMeta: no data");
    assert_eq!(refusal(b"XL2 "), "xlMetaV2.Load xlMeta: no data");
    assert!(refusal(b"XML \x01\x00\x01\x00x").contains("unknown XLv2 header"));
    assert!(refusal(b"XL2 \x02\x00\x01\x00x").contains("unknown major version 2 found"));
    assert_eq!(refusal(b"XL2 \x00\x00\x01\x00x"), "unknown major metadata version");
    assert!(refusal(b"XL2 \x01\x00\x01\x00x").contains("bufLen(1)"));
    let mut record = wrapped(2, &held, &[]);
    let last = record.len() - 1;
    assert!(refusal(&record[..last]).contains("loading CRC"));
    record[last] ^= 1;
    assert_eq!(codec().read_stored(&record), Err(MetadataError::Damaged));
    assert!(refusal(&first(&[0xc0])).contains("loadLegacy.ReadMapHeader"));
    assert!(refusal(&first(&[0x81, 0x01, 0x01])).contains("loadLegacy.ReadMapKey"));
    assert!(refusal(&first(&[0x81, 0xa1, b'a', 0xc1])).contains("loadLegacy.Skip"));
    let versions = encoded(&Map(vec![("Versions", Int(1))]));
    assert!(refusal(&first(&versions)).contains("Versions"));
    assert!(refusal(&first(&payload(vec![Int(1)]))).contains("Versions/0"));
    for kind in 1..=3 {
        let held = payload(vec![Map(vec![("Type", Int(kind))])]);
        assert_eq!(
            codec().read_stored(&first(&held)),
            Err(MetadataError::Damaged),
            "{kind}"
        );
    }
}

fn marker(id: u8, time: i64) -> Item<'static> {
    let id: &'static [u8] = Box::leak(vec![id; 16].into_boxed_slice());
    version(2, "DelObj", Map(vec![("ID", Bin(id)), ("MTime", Int(time))]))
}

#[test]
fn the_versions_of_an_older_container_stand_newest_first() {
    let empty_object = version(1, "V2Obj", Map(Vec::new()));
    let mut later = Map(vec![("MTime", Int(5))]);
    let found = loaded(vec![
        marker(1, 5),
        marker(2, 9),
        version(1, "V2Obj", std::mem::replace(&mut later, Nil)),
        marker(3, 5),
        marker(1, 5),
    ]);
    let order: Vec<_> = found
        .iter()
        .map(|version| (version.header.modified_ns, version.header.kind))
        .collect();
    assert_eq!(order, [(9, 2), (5, 1), (5, 2), (5, 2), (5, 2)]);
    assert_eq!(loaded(vec![empty_object])[0].header.id, [0; 16]);
}

#[test]
fn a_version_takes_the_type_of_the_one_before_it_and_nothing_of_its_record() {
    let full = version(
        1,
        "V2Obj",
        Map(vec![("ID", Bin(&[7; 16])), ("EcM", Int(4)), ("EcN", Int(2))]),
    );
    let partial = Map(vec![("V2Obj", Map(vec![("MTime", Int(1))]))]);
    let found = loaded(vec![full, partial]);
    let header = found
        .iter()
        .find(|version| version.header.modified_ns == 1)
        .unwrap()
        .header;
    assert_eq!((header.id, header.kind, header.parity, header.data), ([0; 16], 1, 0, 0));
}

fn restored(date: &str) -> Vec<(&str, Item<'_>)> {
    vec![("x-amz-restore", Text(date))]
}

fn flags(system: Vec<(&str, Item<'_>)>, user: Vec<(&str, Item<'_>)>) -> u8 {
    let object = Map(vec![("MetaSys", Map(system)), ("MetaUsr", Map(user))]);
    loaded(vec![version(1, "V2Obj", object)])[0].header.flags
}

#[test]
fn the_flags_of_a_header_follow_the_metadata() {
    let status = format!("{PREFIX}transition-status");
    let inline = format!("{PREFIX}inline-data");
    let gone = || vec![(status.as_str(), Bin(b"complete"))];
    assert_eq!(flags(Vec::new(), Vec::new()), 2);
    assert_eq!(flags(vec![(inline.as_str(), Bin(b""))], Vec::new()), 6);
    assert_eq!(flags(gone(), Vec::new()), 0);
    let future = "ongoing-request=\"false\", expiry-date=\"Fri, 01 Jan 2100 00:00:00 GMT\"";
    let past = "ongoing-request=\"false\", expiry-date=\"Mon, 01 Jan 2001 00:00:00 GMT\"";
    assert_eq!(flags(gone(), restored(future)), 2);
    assert_eq!(flags(gone(), restored(past)), 0);
    let free = format!("{PREFIX}free-version");
    let deleted = Map(vec![("MetaSys", Map(vec![(free.as_str(), Bin(b""))]))]);
    assert_eq!(loaded(vec![version(2, "DelObj", deleted)])[0].header.flags, 1);
}

#[test]
fn the_signature_leaves_out_what_differs_between_drives() {
    let signature = |index, tags: Item<'static>, sizes: Item<'static>| {
        let object = Map(vec![
            ("EcIndex", Int(index)),
            ("PartETags", tags),
            ("PartASizes", sizes),
        ]);
        loaded(vec![version(1, "V2Obj", object)])[0].header.signature
    };
    let empty = signature(1, Nil, Nil);
    assert_eq!(signature(2, List(vec![Text("")]), List(Vec::new())), empty);
    assert_ne!(signature(1, List(vec![Text("tag")]), Nil), empty);
    assert_ne!(signature(1, Nil, List(vec![Int(1)])), empty);
}

#[test]
fn a_version_of_the_first_form_has_a_time_and_a_signature_of_its_own() {
    let part = Map(vec![
        ("crc", Map(vec![("CRC32", Text("x"))])),
        ("i", Bin(b"i")),
        ("err", Text("e")),
    ]);
    let object = || {
        Map(vec![
            (
                "Erasure",
                Map(vec![("Index", Int(3)), ("Distribution", List(vec![Int(1)]))]),
            ),
            ("Meta", Map(vec![("a", Text("b")), ("a", Text("c"))])),
            ("Parts", List(vec![part_of(), Map(vec![("i", Bin(b""))])])),
            ("Stat", Map(Vec::new())),
        ])
    };
    fn part_of() -> Item<'static> {
        Map(vec![("e", Text("tag"))])
    }
    let bare = loaded(vec![version(3, "V1Obj", Map(Vec::new()))])[0].header;
    let full = loaded(vec![version(3, "V1Obj", object())])[0].header;
    let listed = loaded(vec![version(
        3,
        "V1Obj",
        Map(vec![
            ("Erasure", Map(vec![("Checksums", List(vec![Map(Vec::new())]))])),
            ("Parts", List(vec![part])),
        ]),
    )])[0]
        .header;
    assert_eq!(bare.modified_ns, full.modified_ns);
    assert_eq!((bare.kind, bare.id, bare.flags), (3, [0; 16], 0));
    assert_ne!(bare.signature, full.signature);
    assert_ne!(bare.signature, listed.signature);
    let unknown = loaded(vec![version(9, "V2Obj", Nil)])[0].header;
    assert_eq!((unknown.signature, unknown.modified_ns), (*b"err\0", bare.modified_ns));
}
