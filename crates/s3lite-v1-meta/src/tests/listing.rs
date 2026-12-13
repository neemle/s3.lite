use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, Version, VersionId, VersionKind};

use super::support::{Pieces, TIME, codec, file, journal, marker, object, pair, pieces, sealed, wrap};

fn header(id: u8, time: i64, kind: u8) -> Vec<u8> {
    let out = msgp::append_bytes(msgp::append_array_header(Vec::new(), 7), &[id; 16]);
    let out = msgp::append_bytes(msgp::append_int64(out, time), &[1, 2, 3, 4]);
    msgp::append_uint8(
        msgp::append_uint8(msgp::append_uint8(msgp::append_uint8(out, kind), 0), 0),
        0,
    )
}

fn body_of(version: Version) -> Vec<u8> {
    pieces(&codec().encode(&journal(vec![version])).unwrap()).remove(0).1
}

fn read(header: Vec<u8>, body: Vec<u8>, metadata_version: u8) -> Result<Journal, MetadataError> {
    codec().decode(&file(3, metadata_version, &vec![(header, body)]))
}

#[test]
fn a_header_that_contradicts_its_body_is_not_detected() {
    let entries: Pieces = vec![(header(9, TIME + 5, 2), body_of(marker(1, TIME)))];
    let record = file(3, 3, &entries);
    let journal = codec().decode(&record).unwrap();
    let found = journal.find(VersionId([9; 16])).unwrap();
    assert_eq!(
        (found.listed.modified_ns, found.listed.kind),
        (TIME + 5, VersionKind::DeleteMarker)
    );
    assert_eq!(
        (found.version.id(), found.version.modified_ns()),
        (VersionId([1; 16]), TIME)
    );
    assert!(journal.find(VersionId([1; 16])).is_none());
    assert_eq!(codec().encode(&journal).unwrap(), record);
}

#[test]
fn the_header_selects_orders_and_is_replaced_from_the_new_body() {
    let mut journal = read(header(9, TIME + 5, 2), body_of(marker(1, TIME)), 3).unwrap();
    codec().add(&mut journal, sealed(wrap(object(2, TIME + 1)))).unwrap();
    assert_eq!(journal.versions[0].listed.id, VersionId([9; 16]));
    codec().add(&mut journal, sealed(wrap(object(9, TIME + 5)))).unwrap();
    assert_eq!(journal.versions.len(), 2);
    assert_eq!(journal.versions[0].listed.kind, VersionKind::Object);
    assert!(codec().remove(&mut journal, VersionId([9; 16])).unwrap().is_some());
}

#[test]
fn removing_an_object_whose_body_is_something_else_reports_corruption() {
    for kind in [1, 3] {
        let mut journal = read(header(9, TIME, kind), body_of(marker(1, TIME)), 3).unwrap();
        let before = journal.clone();
        let refused = codec().remove(&mut journal, VersionId([9; 16]));
        assert_eq!(refused, Err(MetadataError::Corrupt("header")), "{kind}");
        assert_eq!(journal, before);
    }
}

#[test]
fn a_marker_header_over_another_body_is_corrupt_where_times_are_converted() {
    let body = body_of(wrap(object(1, TIME)));
    let refused = read(header(1, TIME, 2), body.clone(), 1).unwrap_err();
    assert_eq!(refused, MetadataError::Corrupt("header"));
    assert!(read(header(1, TIME, 2), body, 2).is_ok());
}

#[test]
fn a_header_of_an_unknown_type_is_corrupt() {
    let refused = read(header(1, TIME, 4), body_of(marker(1, TIME)), 3).unwrap_err();
    assert_eq!(refused, MetadataError::Corrupt("type"));
}

fn marker_body(fields: u32, system: &[u8]) -> Vec<u8> {
    let out = msgp::append_string(msgp::append_map_header(Vec::new(), 4), "Type");
    let out = msgp::append_string(msgp::append_uint8(out, 2), "DelObj");
    let out = msgp::append_string(msgp::append_map_header(out, fields), "ID");
    let out = msgp::append_string(msgp::append_bytes(out, &[1; 16]), "MTime");
    let out = msgp::append_int64(out, TIME - 1);
    let out = msgp::append_int64(msgp::append_string(out, "MTime"), TIME);
    let out = [out, system.to_vec()].concat();
    let out = msgp::append_uint8(msgp::append_string(out, "v"), 5);
    msgp::append_uint8(msgp::append_string(out, "v"), 6)
}

const SYSTEM: &[u8] = b"\xa7MetaSys\x81\xa1z\xc4\x011\xa7MetaSys\x83\xa1a\xc4\x011\xa1b\xc4\x012\xa1a\xc4\x013";

#[test]
fn the_last_of_duplicate_keys_wins() {
    let body = marker_body(5, SYSTEM);
    let record = file(3, 3, &vec![(header(1, TIME, 2), body)]);
    let journal = codec().decode(&record).unwrap();
    let entry = &journal.versions[0];
    assert_eq!((entry.version.modified_ns(), entry.writer_stamp), (TIME, 6));
    assert_eq!(entry.version.system(), [pair("a", "3"), pair("b", "2")]);
    assert_eq!(codec().encode(&journal).unwrap(), record);
}

#[test]
fn a_rewritten_body_holds_each_key_once() {
    let mut journal = read(header(1, TIME, 2), marker_body(5, SYSTEM), 3).unwrap();
    journal.versions[0].writer_stamp = 9;
    let body = pieces(&codec().encode(&journal).unwrap()).remove(0).1;
    assert_eq!(body.windows(7).filter(|window| *window == b"MetaSys").count(), 1);
    assert_eq!(body.windows(5).filter(|window| *window == b"MTime").count(), 1);
}
