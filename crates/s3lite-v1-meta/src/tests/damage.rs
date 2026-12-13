use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DeleteMarker, Journal, LegacyVersion, Version, VersionEntry, VersionFlags, VersionId};

use super::support::{TIME, codec, container, internal, journal, object, wrap};

fn legacy() -> VersionEntry {
    let body = b"\x83\xa4Type\x03\xa5V1Obj\x80\xa1v\x00".to_vec();
    let version = LegacyVersion {
        id: VersionId([9; 16]),
        modified_ns: TIME,
        body,
    };
    VersionEntry {
        version: Version::Legacy(version),
        fingerprint: [1, 2, 3, 4],
        flags: VersionFlags::default(),
        writer_stamp: 0,
    }
}

fn every_shape() -> Journal {
    let mut compressed = object(1, TIME);
    compressed.system = Some(vec![internal("compression", "s2")]);
    compressed.parts.etags = Some(vec![b"abc".to_vec()]);
    compressed.parts.indexes = Some(vec![vec![9, 9]]);
    let system = Some(vec![internal("replica-status", "REPLICA")]);
    let removed = DeleteMarker {
        id: VersionId([2; 16]),
        modified_ns: TIME,
        system,
    };
    let mut built = journal(vec![wrap(compressed), Version::DeleteMarker(removed)]);
    built.versions.push(legacy());
    let free = VersionFlags {
        free_version: true,
        ..VersionFlags::default()
    };
    built.versions.push(VersionEntry {
        flags: free,
        ..legacy()
    });
    built
}

fn block() -> Vec<u8> {
    let record = codec().encode(&every_shape()).unwrap();
    record[13..record.len() - 5].to_vec()
}

#[test]
fn every_shape_is_read_back() {
    let record = codec().encode(&every_shape()).unwrap();
    assert_eq!(codec().decode(&record).unwrap(), every_shape());
}

#[test]
fn a_damaged_byte_never_stops_the_reader() {
    let block = block();
    for filler in [0x00, 0x90, 0xa0, 0xc0, 0xc1, 0xc3, 0xc4, 0xff] {
        let records = (0..block.len()).map(|at| {
            let mut damaged = block.clone();
            damaged[at] = filler;
            container(&damaged, &[])
        });
        let refused = records.filter(|record| codec().decode(record).is_err()).count();
        assert!(refused > 0, "filler {filler}");
    }
}

#[test]
fn a_shortened_block_is_refused() {
    let block = block();
    for length in 0..block.len() {
        assert!(
            codec().decode(&container(&block[..length], &[])).is_err(),
            "length {length}"
        );
    }
}
