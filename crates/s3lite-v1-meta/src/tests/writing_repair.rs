//! Records the server wrote or left as they are: what a write keeps of them is the server's, and what the server's
//! loader refuses is refused, so that a new version is never carried into a record the readers cannot take.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{ObjectPartInfo, XlMetaV2};

use super::loading::{Item, encoded};
use super::support::{file, pieces};
use super::writing_support::{
    DIR, FIRST, SECOND, add_alike, info, same_add, server_add, server_update, settings, update_alike,
};
use crate::drive_format;
use Item::{Bin, Int, List, Map, Text};

fn open() -> s3lite_types::cmd::XlMetaSettings {
    settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX)
}

fn holds(bytes: &[u8], wanted: &[u8]) -> bool {
    bytes.windows(wanted.len()).any(|window| window == wanted)
}

fn uuid(text: &str) -> Vec<u8> {
    let digits = text.replace('-', "");
    (0..16)
        .map(|at| u8::from_str_radix(&digits[2 * at..2 * at + 2], 16).unwrap())
        .collect()
}

type Fields<'a> = Vec<(&'a str, Item<'a>)>;

/// The pieces of an object body: the part columns, then the system and user entries.
struct Pieces<'a> {
    columns: Fields<'a>,
    system: Fields<'a>,
    user: Fields<'a>,
}

/// An object body of the server's shape.
fn body(stamp: i64, pieces: Pieces<'_>) -> Vec<u8> {
    body_with(stamp, pieces, Vec::new())
}

/// The same with more fields in the record of the version.
fn body_with(stamp: i64, pieces: Pieces<'_>, extra: Fields<'_>) -> Vec<u8> {
    let (id, dir) = (uuid(FIRST), uuid(DIR));
    let Pieces { columns, system, user } = pieces;
    let mut object = vec![
        ("ID", Bin(&id)),
        ("DDir", Bin(&dir)),
        ("EcAlgo", Int(1)),
        ("EcM", Int(2)),
        ("EcN", Int(2)),
        ("EcBSize", Int(1 << 20)),
        ("EcIndex", Int(1)),
        ("EcDist", List(vec![Int(1), Int(2), Int(3), Int(4)])),
        ("CSumAlgo", Int(1)),
    ];
    object.extend(columns);
    object.extend([
        ("Size", Int(10)),
        ("MTime", Int(100_000_000_005)),
        ("MetaSys", Map(system)),
        ("MetaUsr", Map(user)),
    ]);
    let mut version = vec![("Type", Int(1)), ("V2Obj", Map(object)), ("v", Int(stamp))];
    version.extend(extra);
    encoded(&Map(version))
}

/// The record of the server for one object with its body replaced.
fn replaced(metadata_version: u8, stored: Vec<u8>) -> Vec<u8> {
    let mut entries = pieces(&same_add(open(), &[], &info(FIRST, 100), "object"));
    entries[0].1 = stored;
    file(3, metadata_version, &entries)
}

#[test]
fn a_part_tag_with_escaped_bytes_is_written_as_the_server_writes_it() {
    let escaped = s3lite_msgp::wire_string_from_bytes(&[0xff, b'x', 0xfe]);
    assert!(escaped.len() > 3, "the text carries escapes");
    let mut found = info(FIRST, 100);
    found.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, e_tag: escaped, ..Default::default() }];
    let first = same_add(open(), &[], &found, "tag");
    same_add(open(), &first, &info(SECOND, 200), "tag on record");
}

#[test]
fn a_metadata_update_keeps_part_columns_of_another_length() {
    let columns = vec![
        ("PartNums", List(vec![Int(1), Int(2)])),
        ("PartETags", List(vec![Text("a"), Text("b"), Text("c")])),
        ("PartSizes", List(vec![Int(5), Int(5)])),
        ("PartASizes", List(vec![Int(5), Int(5)])),
        ("PartIdx", List(vec![Bin(b"x")])),
    ];
    let user = vec![("etag", Text("abc"))];
    let record = replaced(3, body(77, Pieces { columns, system: Vec::new(), user }));
    let kept = server_update(open(), &record, &info(FIRST, 200)).unwrap();
    assert!(holds(&kept, b"\xa9PartETags\x93"), "the server keeps the column");
    update_alike(open(), &record, &info(FIRST, 200), "update");
    add_alike(open(), &record, &info(SECOND, 300), "add");
}

#[test]
fn the_repair_of_an_old_index_keeps_what_the_version_holds() {
    let columns = vec![
        ("PartNums", List(vec![Int(1)])),
        ("PartETags", Item::Nil),
        ("PartSizes", List(vec![Int(10)])),
        ("PartASizes", List(vec![Int(10)])),
        ("PartIdx", List(vec![Bin(b"idx")])),
    ];
    let system = vec![
        ("X-S3lite-Internal-compression", Bin(b"klauspost/compress/s2")),
        ("x-s3lite-internal-healing", Bin(b"1")),
        ("X-S3lite-Internal-data-mov", Bin(b"1")),
    ];
    let user = vec![("x-s3lite-internal-note", Text("v")), ("etag", Text("abc"))];
    let record = replaced(2, body(1_710_000_000, Pieces { columns, system, user }));
    let written = server_add(open(), &record, &info(SECOND, 200)).unwrap();
    assert!(holds(&written, b"healing"), "the server keeps the entries it stored");
    add_alike(open(), &record, &info(SECOND, 200), "repair");
}

#[test]
fn a_first_form_body_the_server_refuses_is_refused() {
    let columns = || vec![("PartNums", List(vec![Int(1)])), ("PartSizes", List(vec![Int(5)]))];
    let pieces = || Pieces { columns: columns(), system: Vec::new(), user: Vec::new() };
    let record = |body: Vec<u8>| {
        let versions = [&[0x81, 0xa8][..], &b"Versions"[..], &[0x91][..], body.as_slice()].concat();
        [&b"XL2 1   "[..], &versions].concat()
    };
    let clean = record(body(77, pieces()));
    assert!(drive_format(open()).decode(&clean).is_ok(), "the codec reads what is clean");
    // a field the codec does not read for this kind of version, with a value the server cannot take
    let broken = record(body_with(77, pieces(), vec![("DelObj", Int(5))]));
    assert!(XlMetaV2::with_settings(open()).load(&broken).is_err());
    assert!(drive_format(open()).decode(&broken).is_err());
    assert!(drive_format(open()).with_version(&broken, &info(SECOND, 200)).is_err());
}
