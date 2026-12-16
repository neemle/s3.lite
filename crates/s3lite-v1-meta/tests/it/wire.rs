use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{Journal, Listed, ShardCounts, VersionEntry, VersionFlags};
use xxhash_rust::xxh64::xxh64;

use super::support::{TIME, codec, journal, marker, object, wrap};

const ID: [u8; 18] = [0xc4, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17];

fn time_bytes() -> Vec<u8> {
    [&[0xd3], TIME.to_be_bytes().as_slice()].concat()
}

fn marker_record() -> Journal {
    let entry = VersionEntry {
        listed: Listed::of(&marker(17, TIME)),
        version: marker(17, TIME),
        fingerprint: [1, 2, 3, 4],
        flags: VersionFlags::default(),
        writer_stamp: 0,
        shards: ShardCounts::default(),
        carried: None,
    };
    Journal {
        versions: vec![entry],
        ..Journal::default()
    }
}

fn expected_marker_record() -> Vec<u8> {
    let time = time_bytes();
    let header = [&[0x97][..], &ID, &time, &[0xc4, 4, 1, 2, 3, 4, 2, 0, 0, 0]].concat();
    let body = [
        &b"\x83\xa4Type\x02\xa6DelObj\x82\xa2ID"[..],
        &ID,
        b"\xa5MTime",
        &time,
        b"\xa1v\x00",
    ]
    .concat();
    let block = [
        &[3, 3, 1, 0xc4, header.len() as u8][..],
        &header,
        &[0xc4, body.len() as u8],
        &body,
    ]
    .concat();
    let crc = (xxh64(&block, 0) as u32).to_be_bytes();
    let length = (block.len() as u32).to_be_bytes();
    [&b"XL2 \x01\x00\x03\x00\xc6"[..], &length, &block, &[0xce], &crc].concat()
}

#[test]
fn a_delete_marker_is_written_as_the_specification_states() {
    assert_eq!(codec().encode(&marker_record()).unwrap(), expected_marker_record());
    assert_eq!(codec().decode(&expected_marker_record()).unwrap(), marker_record());
}

fn holds(record: &[u8], part: &[u8]) -> bool {
    record.windows(part.len()).any(|window| window == part)
}

#[test]
fn signed_fields_take_signed_forms_and_keys_keep_their_order() {
    let mut big = object(1, TIME);
    big.parts.numbers = vec![200];
    big.size = -5;
    let record = codec().encode(&journal(vec![wrap(big)])).unwrap();
    assert!(holds(&record, b"\xa8PartNums\x91\xd1\x00\xc8"));
    assert!(holds(&record, b"\xa4Size\xfb"));
    assert!(holds(&record, b"\xa5V2Obj\xde\x00\x11\xa2ID"));
    assert!(holds(&record, b"\xa9PartETags\xc0\xa9PartSizes"));
    assert!(holds(
        &record,
        b"\xa7MetaSys\x80\xa7MetaUsr\x81\xa4etag\xa3abc\xa1v\x07"
    ));
}

#[test]
fn a_compression_index_adds_the_eighteenth_key() {
    let mut compressed = object(1, TIME);
    compressed.parts.indexes = Some(vec![vec![9, 9]]);
    compressed.system = None;
    compressed.user = None;
    let written = journal(vec![wrap(compressed)]);
    let record = codec().encode(&written).unwrap();
    assert!(holds(&record, b"\xa5V2Obj\xde\x00\x12"));
    assert!(holds(&record, b"\xa7PartIdx\x91\xc4\x02\x09\x09\xa4Size"));
    assert!(holds(&record, b"\xa7MetaSys\x80\xa7MetaUsr\x80"));
    let read = codec().decode(&record).unwrap();
    assert_eq!(codec().encode(&read).unwrap(), record);
}

#[test]
fn every_optional_column_comes_back() {
    let mut full = object(2, TIME);
    full.parts.numbers = vec![1, 2];
    full.parts.etags = Some(vec![b"a".to_vec(), Vec::new()]);
    full.parts.stored_sizes = vec![5 << 20, 1];
    full.parts.client_sizes = None;
    full.system = Some(vec![super::support::internal("crc", "\u{1}")]);
    let written = journal(vec![wrap(full), marker(3, TIME - 1)]);
    let record = codec().encode(&written).unwrap();
    assert_eq!(codec().decode(&record).unwrap(), written);
}
