use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirectory, Journal, MetadataError, Version, VersionId};

use super::support::{TIME, codec, file, from_hex, object, pieces, unreadable, wrap};
use crate::wire::cursor::Cursor;

fn stored() -> Journal {
    codec()
        .decode(&from_hex(include_str!("../../tests/fixtures/legacy_entry.hex")))
        .unwrap()
}

#[test]
fn a_legacy_entry_is_a_full_version() {
    let journal = stored();
    let Version::Legacy(found) = &journal.versions[0].version else {
        panic!("legacy")
    };
    assert_eq!((found.id, found.object.size), (VersionId::default(), 5));
    assert_eq!(
        (found.object.erasure.data_shards, found.object.erasure.parity_shards),
        (2, 2)
    );
    assert_eq!(
        (found.object.erasure.block_size, found.object.erasure.distribution.len()),
        (10 << 20, 4)
    );
    assert_eq!(found.object.erasure.checksums[0].algorithm, 3);
    assert_eq!(
        (found.object.parts[0].number, found.object.parts[0].client_size),
        (1, 5)
    );
    assert_eq!(found.object.parts[0].modified_ns, found.modified_ns);
    assert_eq!(found.object.meta, vec![(b"etag".to_vec(), b"abc".to_vec())]);
}

#[test]
fn deleting_it_returns_its_data_directory() {
    let mut journal = stored();
    let removed = codec().remove(&mut journal, VersionId::default()).unwrap().unwrap();
    assert_eq!(
        removed.unreferenced_data_dir,
        Some(DataDirectory::Named(b"legacy".to_vec()))
    );
}

#[test]
fn it_is_carried_unchanged_and_replaced_only_by_its_own_id() {
    let mut journal = stored();
    let original = journal.versions[0].clone();
    codec()
        .add(&mut journal, codec().seal(wrap(object(1, TIME)), 7).unwrap())
        .unwrap();
    let written = codec().encode(&journal).unwrap();
    assert_eq!(
        codec().decode(&written).unwrap().find(VersionId::default()),
        Some(&original)
    );
    assert!(codec().seal(original.version, 0).is_err());
    codec()
        .add(&mut journal, codec().seal(wrap(object(0, TIME)), 7).unwrap())
        .unwrap();
    assert!(
        journal
            .versions
            .iter()
            .all(|entry| !matches!(entry.version, Version::Legacy(_)))
    );
}

fn changed(from: &[u8], to: &[u8]) -> Option<MetadataError> {
    let mut entries = pieces(&codec().encode(&stored()).unwrap());
    let body = &mut entries[0].1;
    let at = body.windows(from.len()).position(|window| window == from).unwrap();
    body[at..at + to.len()].copy_from_slice(to);
    let read = codec().decode(&file(3, 3, &entries)).unwrap();
    unreadable(&read.versions[0].version)
}

#[test]
fn an_invalid_legacy_object_is_corrupt_when_read() {
    let corrupt = Some(MetadataError::Corrupt("legacy object"));
    assert_eq!(changed(b"1.0.1", b"2.0.0"), corrupt);
    assert_eq!(changed(b"1.0.1", b"1.0.0"), None);
    assert_eq!(changed(b"Format\xa2xl", b"Format\xa2xx"), corrupt);
    assert_eq!(changed(b"DataBlocks\x02", b"DataBlocks\x00"), corrupt);
}

#[test]
fn a_missing_legacy_key_reads_as_zero() {
    assert_eq!(changed(b"Checksums", b"Checksumx"), None);
    assert_eq!(
        changed(b"Erasure", b"Erasurx"),
        Some(MetadataError::Corrupt("legacy object"))
    );
}

fn with_value(key: &str, value: &[u8]) -> Option<MetadataError> {
    let mut entries = pieces(&codec().encode(&stored()).unwrap());
    let body = &mut entries[0].1;
    let name = [&[0xa0 | key.len() as u8][..], key.as_bytes()].concat();
    let at = body.windows(name.len()).position(|window| window == name).unwrap() + name.len();
    let length = Cursor::new(&body[at..]).raw().unwrap().len();
    body.splice(at..at + length, value.iter().copied());
    let read = codec().decode(&file(3, 3, &entries)).unwrap();
    unreadable(&read.versions[0].version)
}

#[test]
fn every_value_of_another_type_is_unreadable() {
    let object = [
        "V1Obj", "Version", "Format", "Stat", "Size", "ModTime", "Erasure", "Meta", "Parts", "DataDir",
    ];
    let erasure = [
        "Algorithm",
        "DataBlocks",
        "ParityBlocks",
        "BlockSize",
        "Index",
        "Distribution",
        "Checksums",
    ];
    let inside = ["PartNumber", "Hash", "e", "n", "s", "as", "mt"];
    for key in object.iter().chain(&erasure).chain(&inside) {
        assert!(with_value(key, &[0xc3]).is_some(), "{key}");
    }
    for key in ["Parts", "Checksums", "Distribution"] {
        assert!(with_value(key, &[0x91, 0xc3]).is_some(), "{key}");
    }
    assert!(with_value("Parts", b"\x91\x81\xa1i\xc3").is_some());
    assert!(with_value("ParityBlocks", &[0x03]).is_some());
    assert_eq!(
        with_value("ParityBlocks", &[0xff]),
        Some(MetadataError::Corrupt("legacy object"))
    );
}

#[test]
fn an_unknown_key_of_a_legacy_object_is_not_signed() {
    let mut body = pieces(&codec().encode(&stored()).unwrap()).remove(0).1;
    let at = body.windows(5).position(|window| window == b"V1Obj").unwrap() + 5;
    assert_eq!(body[at] & 0xf0, 0x80);
    body[at] += 1;
    body.splice(at + 1..at + 1, *b"\xa2zz\x01");
    let mut record = b"XL2 1   \x81\xa8Versions\x91".to_vec();
    record.extend_from_slice(&body);
    let read = codec().decode(&record).unwrap();
    assert_eq!(read.versions[0].fingerprint, stored().versions[0].fingerprint);
}
