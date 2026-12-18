use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, MetadataError, Version, VersionEntry};
use xxhash_rust::xxh64::xxh64;

use super::support::{Pieces, codec, file, from_hex, pieces, unreadable};

fn outer_map(bodies: &[Vec<u8>]) -> Vec<u8> {
    let head = msgp::append_string(msgp::append_map_header(Vec::new(), 2), "Extra");
    let head = msgp::append_string(msgp::append_nil(head), "Versions");
    let head = msgp::append_array_header(head, bodies.len() as u32);
    bodies.iter().fold(head, |out, body| [out, body.clone()].concat())
}

pub(super) fn older(minor: u8, bodies: &[Vec<u8>], inline: &[u8]) -> Vec<u8> {
    let head = [&b"XL2 \x01\x00"[..], &[minor, 0]].concat();
    let map = outer_map(bodies);
    if minor == 0 {
        return [head, map].concat();
    }
    let crc = (xxh64(&map, 0) as u32).to_be_bytes();
    let block = msgp::append_bytes(head, &map);
    let check = if minor == 2 {
        [&[0xce], &crc[..]].concat()
    } else {
        Vec::new()
    };
    [block, check, inline.to_vec()].concat()
}

fn marker_body(delete_marker: &str) -> Vec<u8> {
    [&b"\x82\xa4Type\x02\xa6DelObj"[..], &from_hex(delete_marker)].concat()
}

fn readable(journal: &Journal) -> bool {
    journal
        .versions
        .iter()
        .all(|entry| unreadable(&entry.version).is_none())
}

fn rewritten_is_current(journal: &Journal) {
    let record = codec().encode(journal).unwrap();
    assert!(record.starts_with(b"XL2 \x01\x00\x03\x00"));
    assert_eq!(&codec().decode(&record).unwrap(), journal);
}

#[test]
fn a_stored_container_of_the_first_form_is_read() {
    let stored = include_bytes!("../../../../tests/fixtures/reference_golden/cmd/testdata/xl.meta");
    let journal = codec().decode(stored).unwrap();
    assert!(readable(&journal) && journal.versions.len() == 1);
    let Version::Object(object) = &journal.versions[0].version else {
        panic!("object")
    };
    assert_eq!(
        (object.parts.etags.clone(), journal.versions[0].writer_stamp),
        (None, 0)
    );
    let record = codec().encode(&journal).unwrap();
    let body = pieces(&record).remove(0).1;
    assert!(stored.windows(body.len()).any(|window| window == body));
    rewritten_is_current(&journal);
}

#[test]
fn a_stored_container_with_a_checksum_is_read() {
    let stored = from_hex(include_str!("../../tests/fixtures/container_one_two.hex"));
    let journal = codec().decode(&stored).unwrap();
    assert!(readable(&journal) && !journal.versions.is_empty());
    rewritten_is_current(&journal);
}

#[test]
fn the_inline_section_of_an_older_container_follows_it() {
    let body = marker_body(include_str!("../../tests/fixtures/marker_body_empty.hex"));
    for minor in [1, 2] {
        let journal = codec()
            .decode(&older(minor, std::slice::from_ref(&body), b"\x01\x81\xa1a\xc4\x01b"))
            .unwrap();
        assert_eq!(journal.inline.len(), 1, "minor {minor}");
    }
    let mut damaged = older(2, &[body], &[]);
    *damaged.last_mut().unwrap() ^= 1;
    assert_eq!(
        codec().decode(&damaged).unwrap_err(),
        MetadataError::Corrupt("checksum")
    );
}

#[test]
fn headers_of_an_older_container_are_derived_and_sorted() {
    let bodies = [
        marker_body(include_str!("../../tests/fixtures/marker_body_empty.hex")),
        marker_body(include_str!("../../tests/fixtures/marker_body_filled.hex")),
        marker_body(include_str!("../../tests/fixtures/marker_body_absent.hex")),
    ];
    let journal = codec().decode(&older(0, &bodies, &[])).unwrap();
    assert!(readable(&journal));
    let times: Vec<i64> = journal
        .versions
        .iter()
        .map(|entry| entry.version.modified_ns())
        .collect();
    assert!(times[0] > times[1] && times[1] == times[2]);
    assert!(journal.versions.iter().all(|entry| entry.fingerprint != [0; 4]));
    rewritten_is_current(&journal);
}

#[test]
fn the_derived_header_of_a_legacy_body_equals_the_stored_one() {
    let stored = codec()
        .decode(&from_hex(include_str!("../../tests/fixtures/legacy_entry.hex")))
        .unwrap();
    let body = pieces(&codec().encode(&stored).unwrap()).remove(0).1;
    let journal = codec().decode(&older(2, &[body], &[])).unwrap();
    let parts = |entry: &VersionEntry| (entry.fingerprint, entry.flags, entry.shards, entry.version.clone());
    assert_eq!(parts(&journal.versions[0]), parts(&stored.versions[0]));
}

#[test]
fn an_older_container_that_cannot_be_converted_is_refused() {
    let refused = codec().decode(&older(0, &[vec![0x80]], &[])).unwrap_err();
    assert_eq!(refused, MetadataError::Corrupt("type"));
    let empty = codec().decode(b"XL2 1   \x80").unwrap();
    assert!(empty.versions.is_empty());
    // what follows the map is not read
    assert!(codec().decode(b"XL2 1   \x80\x00").unwrap().versions.is_empty());
    assert!(codec().decode(b"XL2 1   \xc3").is_err());
    // a key that is no text, a value that is cut short and a list of versions that is no array
    for payload in [&b"\x81\x00\x00"[..], b"\x81\xa1k", b"\x81\xa8Versions\x00"] {
        assert!(codec().decode(&[&b"XL2 1   "[..], payload].concat()).is_err());
    }
    assert!(codec().decode(b"XL2 \x01\x00\x01\x00\xc0").is_err());
}

#[test]
fn stored_records_of_the_second_header_form_are_read() {
    let drive = include_bytes!(concat!(
        "../../../../tests/fixtures/reference_golden/buildscripts/cicd-corpus/",
        "disk2/bucket/testobj/xl.meta"
    ));
    let mut records = vec![drive.to_vec()];
    records.push(from_hex(include_str!("../../tests/fixtures/drive_1_header_two.hex")));
    records.push(from_hex(include_str!("../../tests/fixtures/drive_2_header_two.hex")));
    for record in records {
        let journal = codec().decode(&record).unwrap();
        assert!(readable(&journal) && !journal.versions.is_empty());
        assert!(journal.versions.iter().all(|entry| entry.shards.data == 0));
        rewritten_is_current(&journal);
    }
}

#[test]
fn short_headers_read_the_missing_fields_as_zero() {
    let header = [&[0x97, 0xc4, 16][..], &[0; 16], &[1]].concat();
    let body = b"\x83\xa4Type\x02\xa6DelObj\x82\xa2ID\xc4\x10\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xa5MTime\x01\xa1v\x00";
    let second: Pieces = vec![(
        [&[0x95], &header[1..], b"\xc4\x04\x01\x02\x03\x04\x02\x00"].concat(),
        body.to_vec(),
    )];
    let read = codec().decode(&file(2, 2, &second)).unwrap();
    assert_eq!(
        (read.versions[0].fingerprint, read.versions[0].shards.data),
        ([1, 2, 3, 4], 0)
    );
    let first: Pieces = vec![([&[0x94], &header[1..], b"\x02\x00"].concat(), body.to_vec())];
    let read = codec().decode(&file(1, 0, &first)).unwrap();
    assert_eq!(read.versions[0].fingerprint, [0; 4]);
    assert!(readable(&read));
}

#[test]
fn a_damaged_body_or_list_refuses_an_older_container() {
    for minor in [0, 1, 2] {
        let refused = codec().decode(&older(minor, &[vec![0x80]], &[])).unwrap_err();
        assert_eq!(refused, MetadataError::Corrupt("type"), "minor {minor}");
    }
    assert!(codec().decode(b"XL2 1   \x81\xa8Versions\xc3").is_err());
}

#[test]
fn a_negative_size_of_a_part_in_a_container_of_an_older_form_does_not_block_a_delete() {
    use super::deleting_support::{record_of, removal};
    use super::deleting::apart;
    use super::writing_support::{FIRST, SECOND, info, settings};
    use crate::drive_format;
    use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[info(FIRST, 100), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    for entry in &mut journal.versions {
        if let Version::Object(object) = &mut entry.version {
            object.parts.stored_sizes.iter_mut().for_each(|size| *size = -1);
        }
    }
    let bodies: Vec<Vec<u8>> = pieces(&format.encode(&journal).unwrap()).into_iter().map(|(_, body)| body).collect();
    for minor in 0..=2 {
        let stored = older(minor, &bodies, &[]);
        let loaded = format.decode(&stored).unwrap();
        assert!(loaded.versions.iter().all(|entry| matches!(entry.version, Version::Unreadable(_))), "minor {minor}");
        let deleted = format.without_versions(&stored, &[removal(FIRST)], false).unwrap();
        assert_eq!(format.decode(&deleted.record.unwrap()).unwrap().versions.len(), 1, "minor {minor}");
    }
}
