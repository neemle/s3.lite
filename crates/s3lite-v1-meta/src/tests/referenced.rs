use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, UnreadableVersion, Version, VersionEntry, VersionKind};

use super::support::{TIME, codec, from_hex, journal, marker, object, pieces, wrap};

fn names(data_dir: u8, id: u8) -> Vec<Vec<u8>> {
    let dashed = |byte: u8| {
        let pair = format!("{byte:02x}");
        [4, 2, 2, 2, 6].map(|count| pair.repeat(count)).join("-").into_bytes()
    };
    vec![dashed(data_dir), dashed(id)]
}

fn referenced(entry: VersionEntry) -> Result<Vec<Vec<u8>>, MetadataError> {
    let journal = Journal {
        versions: vec![entry],
        ..Journal::default()
    };
    codec().referenced_data(&journal)
}

fn body() -> Vec<u8> {
    let record = codec().encode(&journal(vec![wrap(object(1, TIME))])).unwrap();
    pieces(&record).remove(0).1
}

fn refused(reason: MetadataError, kind: VersionKind, body: Vec<u8>) -> VersionEntry {
    let mut entry = journal(vec![wrap(object(1, TIME))]).versions.remove(0);
    entry.listed.kind = kind;
    entry.version = Version::Unreadable(UnreadableVersion {
        id: entry.listed.id,
        modified_ns: TIME,
        kind,
        reason,
        body,
    });
    entry
}

#[test]
fn each_object_names_its_data_directory_and_its_inline_entry() {
    let journal = journal(vec![wrap(object(1, TIME)), marker(2, TIME), wrap(object(0, TIME))]);
    let found = codec().referenced_data(&journal).unwrap();
    let mut expected = names(101, 1);
    expected.extend([names(100, 0).remove(0), b"null".to_vec()]);
    assert_eq!(found, expected);
}

#[test]
fn an_older_entry_names_its_data_directory_only() {
    let stored = codec()
        .decode(&from_hex(include_str!("../../tests/fixtures/legacy_entry.hex")))
        .unwrap();
    let Version::Legacy(legacy) = &stored.versions[0].version else {
        panic!("legacy")
    };
    assert_eq!(
        codec().referenced_data(&stored),
        Ok(vec![legacy.object.data_dir.clone()])
    );
}

#[test]
fn an_object_refused_for_a_value_still_names_its_data() {
    let entry = refused(MetadataError::Invalid("coding algorithm"), VersionKind::Object, body());
    assert_eq!(referenced(entry), Ok(names(101, 1)));
}

#[test]
fn a_version_that_cannot_be_told_apart_is_an_error() {
    let damaged = MetadataError::Corrupt("record");
    let invalid = MetadataError::Invalid("shard counts");
    assert_eq!(referenced(refused(damaged, VersionKind::Object, body())), Err(damaged));
    assert_eq!(referenced(refused(invalid, VersionKind::Legacy, body())), Err(invalid));

    let mut contradicting = journal(vec![wrap(object(1, TIME))]).versions.remove(0);
    contradicting.listed.kind = VersionKind::Legacy;
    assert_eq!(referenced(contradicting), Err(MetadataError::Corrupt("header")));
}

#[test]
fn a_refused_object_whose_names_cannot_be_read_is_an_error() {
    let invalid = MetadataError::Invalid("shard counts");
    let section = |fields: &[&str]| {
        let out = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "V2Obj");
        let out = msgp::append_map_header(out, fields.len() as u32);
        fields
            .iter()
            .fold(out, |out, name| msgp::append_uint8(msgp::append_string(out, name), 1))
    };
    let unreadable = [
        vec![0xc1],
        vec![0x80],
        vec![0x81, 0xa5, b'V', b'2', b'O', b'b', b'j', 0x01],
        section(&["ID"]),
        section(&["DDir"]),
    ];
    for found in unreadable {
        assert!(referenced(refused(invalid, VersionKind::Object, found)).is_err());
    }
}
