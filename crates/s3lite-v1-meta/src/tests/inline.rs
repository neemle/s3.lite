use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{DataDirId, InlineData, Journal, MetadataError, VersionId};

use super::support::{TIME, codec, journal, object, wrap};

const ID_TEXT: &str = "01010101-0101-0101-0101-010101010101";

fn with_inline() -> Journal {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    codec().set_inline_shard(&mut built, VersionId([1; 16]), b"shard".to_vec());
    built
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
    assert_eq!(
        built.inline,
        vec![InlineData {
            key: b"null".to_vec(),
            shard: Vec::new()
        }]
    );
    codec().set_inline_shard(&mut built, VersionId::default(), b"new".to_vec());
    assert_eq!(built.inline.len(), 1);
    assert_eq!(codec().inline_shard(&built, VersionId::default()), Some(&b"new"[..]));
}

#[test]
fn a_data_directory_name_is_accepted_as_the_key() {
    let mut built = journal(vec![wrap(object(1, TIME))]);
    let key = b"65656565-6565-6565-6565-656565656565".to_vec();
    built.inline.push(InlineData {
        key,
        shard: b"by dir".to_vec(),
    });
    assert_eq!(built.versions[0].version.data_dir(), Some(DataDirId([101; 16])));
    assert_eq!(codec().inline_shard(&built, VersionId([1; 16])), Some(&b"by dir"[..]));
    assert_eq!(codec().inline_shard(&built, VersionId([9; 16])), None);
}

#[test]
fn a_damaged_section_keeps_the_leading_entries() {
    let record = codec().encode(&with_inline()).unwrap();
    let decoded = codec().decode(&record[..record.len() - 2]).unwrap();
    assert!(decoded.inline.is_empty());
    let mut two = with_inline();
    two.inline.push(InlineData {
        key: b"null".to_vec(),
        shard: b"second".to_vec(),
    });
    let record = codec().encode(&two).unwrap();
    let decoded = codec().decode(&record[..record.len() - 2]).unwrap();
    assert_eq!(decoded.inline, with_inline().inline);
}

#[test]
fn an_unknown_inline_form_is_refused() {
    let mut record = codec().encode(&journal(Vec::new())).unwrap();
    record.push(2);
    assert_eq!(codec().decode(&record).unwrap_err(), MetadataError::NewerForm);
    *record.last_mut().unwrap() = 1;
    record.push(0x90);
    assert!(codec().decode(&record).unwrap().inline.is_empty());
}

#[test]
fn a_delete_marker_has_no_inline_shard() {
    let built = super::support::journal(vec![super::support::marker(3, super::support::TIME)]);
    assert_eq!(
        codec().inline_shard(&built, s3lite_stored_model::VersionId([3; 16])),
        None
    );
}
