//! The text of an xl.json read as the one legacy version it describes, against what the server makes of the same text.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_ports::ports::oldest::OldestFormat;
use s3lite_stored_model::{MetadataError, Version, VersionId};
use s3lite_time::Timestamp;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_types::cmd::{ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV2};

use super::reading_support::drive;
use super::writing_support::{FIRST, info, settings};

fn text(size: i64, data_dir: &str) -> Vec<u8> {
    let mut legacy = XlMetaV1Object::default();
    legacy.version = "1.0.1".into();
    legacy.format = "xl".into();
    legacy.stat = StatInfo { size, mod_time: Timestamp::from_secs_nanos(50, 7), ..Default::default() };
    legacy.erasure = info(FIRST, 1).erasure;
    legacy.erasure.algorithm = "ReedSolomon".into();
    legacy.parts = vec![ObjectPartInfo { number: 1, size, actual_size: size, ..Default::default() }];
    legacy.data_dir = data_dir.into();
    serde_json::to_vec(&legacy).unwrap()
}

fn server(json: &[u8]) -> Version {
    let mut loaded = XlMetaV2::with_settings(settings(MetaPrefix::S3lite, i64::MAX));
    loaded.load_or_convert(json).unwrap();
    let record = loaded.append_to(Vec::new()).unwrap();
    drive().decode(&record).unwrap().versions.remove(0).version
}

#[test]
fn the_text_is_the_legacy_version_the_server_makes_of_it() {
    let json = text(10, "");
    let journal = drive().convert(&json, false).unwrap();
    assert_eq!(journal.versions.len(), 1);
    let (Version::Legacy(mine), Version::Legacy(theirs)) = (&journal.versions[0].version, server(&json)) else {
        panic!("legacy")
    };
    assert_eq!(mine.id, VersionId::default());
    assert_eq!((mine.id, &mine.object, mine.modified_ns), (theirs.id, &theirs.object, theirs.modified_ns));
}

#[test]
fn a_converted_one_has_the_converted_data_directory() {
    let journal = drive().convert(&text(10, "other"), true).unwrap();
    let Version::Legacy(found) = &journal.versions[0].version else {
        panic!("legacy")
    };
    assert_eq!(found.object.data_dir, b"legacy");
    let kept = drive().convert(&text(10, "other"), false).unwrap();
    let Version::Legacy(found) = &kept.versions[0].version else {
        panic!("legacy")
    };
    assert_eq!(found.object.data_dir, b"other");
    assert!(drive().encode(&journal).unwrap().starts_with(b"XL2 "));
}

#[test]
fn text_that_is_no_valid_object_is_corrupt() {
    let corrupt = Err(MetadataError::Corrupt("oldest form"));
    assert_eq!(drive().convert(b"{broken", false), corrupt);
    assert_eq!(drive().convert(b"", true), corrupt);
    let invalid = Err(MetadataError::Corrupt("legacy object"));
    assert_eq!(drive().convert(b"{}", false), invalid);
    let mut damaged = XlMetaV1Object::default();
    damaged.version = "1.0.1".into();
    damaged.format = "xl".into();
    assert_eq!(drive().convert(&serde_json::to_vec(&damaged).unwrap(), false), invalid);
    // a count that no integer of the record can hold passes the check of the text and not the one of the record
    damaged.erasure.data_blocks = usize::MAX;
    damaged.erasure.parity_blocks = 1;
    assert!(drive().convert(&serde_json::to_vec(&damaged).unwrap(), false).is_err());
}
