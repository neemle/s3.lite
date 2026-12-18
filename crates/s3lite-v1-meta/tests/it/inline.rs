use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirId, DataDirectory, InlineData, Journal, VersionId};

use super::support::{TIME, codec, container, journal, marker, object, wrap};

const ID_TEXT: &str = "01010101-0101-0101-0101-010101010101";
const DIR_TEXT: &str = "65656565-6565-6565-6565-656565656565";

fn with_inline() -> Journal {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    codec().set_inline_shard(&mut built, VersionId([1; 16]), b"shard".to_vec());
    built
}

fn item(key: &str, shard: &[u8]) -> InlineData {
    InlineData {
        key: key.as_bytes().to_vec(),
        shard: shard.to_vec(),
    }
}

fn read(section: &[u8]) -> Journal {
    codec().decode(&container(&[3, 3, 0], section)).unwrap()
}

#[test]
fn inline_data_follows_the_checksum() {
    let record = codec().encode(&with_inline()).unwrap();
    let tail = [&[1, 0x81, 0xd9, 36][..], ID_TEXT.as_bytes(), &[0xc4, 5], b"shard"].concat();
    assert!(record.ends_with(&tail));
    let decoded = codec().decode(&record).unwrap();
    assert_eq!(codec().inline_shard(&decoded, VersionId([1; 16])), Some(&b"shard"[..]));
}

#[test]
fn the_null_version_is_named_null() {
    let mut built = journal(vec![wrap(object(0, TIME))]);
    codec().set_inline_shard(&mut built, VersionId::default(), Vec::new());
    assert_eq!(built.inline, vec![item("null", b"")]);
    codec().set_inline_shard(&mut built, VersionId::default(), b"new".to_vec());
    assert_eq!(built.inline.len(), 1);
    assert_eq!(codec().inline_shard(&built, VersionId::default()), Some(&b"new"[..]));
}

#[test]
fn a_data_directory_name_is_accepted_as_the_key() {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    built.inline.push(item(DIR_TEXT, b"by dir"));
    let data_dir = built.versions[0].version.data_dir();
    assert_eq!(data_dir, Some(DataDirectory::Id(DataDirId([101; 16]))));
    assert_eq!(codec().inline_shard(&built, VersionId([1; 16])), Some(&b"by dir"[..]));
    assert_eq!(codec().inline_shard(&built, VersionId([9; 16])), None);
}

#[test]
fn an_empty_value_falls_back_to_the_data_directory() {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    built.inline = vec![item(ID_TEXT, b""), item(DIR_TEXT, b"x")];
    assert_eq!(codec().inline_shard(&built, VersionId([1; 16])), Some(&b"x"[..]));
    built.inline.pop();
    assert_eq!(codec().inline_shard(&built, VersionId([1; 16])), None);
}

#[test]
fn a_damaged_section_keeps_the_entries_before_the_damage() {
    let record = codec().encode(&with_inline()).unwrap();
    let decoded = codec().decode(&record[..record.len() - 2]).unwrap();
    assert!(decoded.inline.is_empty());
    let kept = vec![item("a", b"b")];
    assert_eq!(read(b"\x01\x82\xa1a\xc4\x01b\xa1c\xa1d").inline, kept);
    assert_eq!(read(b"\x01\x83\xa1a\xc4\x01b\xa0\xc4\x00\xa1c\xc4\x00").inline, kept);
    assert_eq!(read(b"\x01\x82\xa1a\xc4\x01b\xc3\xc4\x00").inline, kept);
}

#[test]
fn a_section_of_an_unusable_start_is_dropped_whole() {
    for section in [
        &[9, 9][..],
        &[2],
        &[1, 0xc0],
        &[1, 0xdf, 0xff, 0xff, 0xff, 0xff],
        &[1, 0x82, 0xa1],
    ] {
        let decoded = read(section);
        assert!(
            decoded.inline.is_empty() && decoded.inline_tail.is_empty(),
            "{section:?}"
        );
    }
}

#[test]
fn bytes_after_the_declared_entries_stay_in_place() {
    for section in [&b"\x01\x81\xa1a\xc4\x01brest"[..], b"\x01\x80rest"] {
        let decoded = read(section);
        assert_eq!(decoded.inline_tail, b"rest");
        assert_eq!(codec().encode(&decoded).unwrap(), container(&[3, 3, 0], section));
    }
}

#[test]
fn a_delete_marker_has_no_inline_shard() {
    let built = journal(vec![marker(3, TIME)]);
    assert_eq!(codec().inline_shard(&built, VersionId([3; 16])), None);
}
