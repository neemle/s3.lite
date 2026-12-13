use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirectory, Journal, MetadataError, Version, VersionId};

use super::support::{TIME, codec, file, from_hex, journal, object, pieces, unreadable, wrap};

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
    assert_eq!(codec().decode(&written).unwrap().versions[1], original);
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
