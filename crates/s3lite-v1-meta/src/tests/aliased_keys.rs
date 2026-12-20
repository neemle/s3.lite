//! What the sixth review of the deletes and the renames found: a write that puts a shard where another version reads, in
//! whatever way it spells the id, a delete that takes a shard a version of the first form reads, and a marker that is listed
//! under the id of another version. Where the server loses data the test states the safe behaviour; the deviation is
//! deliberate.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::Version;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, ObjectPartInfo, StatInfo, XlMetaSettings, XlMetaV1Object, XlMetaV2};

use super::deleting::{apart, inline, placed};
use super::deleting_review::id_of;
use super::deleting_support::{record_of, removal};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, settings};
use crate::drive_format;

const NIL: &str = "00000000-0000-0000-0000-000000000000";
const MIXED: &str = "abcdefab-cdef-4abc-8def-abcdefabcdef";

#[test]
fn a_write_of_inline_data_is_refused_where_a_version_reads_that_key_as_its_directory_with_no_shard_there() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND names the id of FIRST as its directory and no shard is kept under it yet
    let record = record_of(setup, &[placed(info(SECOND, 200), FIRST)]);
    for healing in [false, true] {
        assert!(format.with_renamed_version(&record, &inline(FIRST, 300, 7), healing).is_err(), "healing {healing}");
    }
    // a directory no other version names is no obstacle
    let free = record_of(setup, &[apart(SECOND, 200)]);
    assert!(format.with_renamed_version(&free, &inline(FIRST, 300, 7), false).is_ok());
    assert!(format.with_renamed_version(&free, &inline(FIRST, 300, 7), true).is_ok());
}

#[test]
fn a_write_under_the_id_of_all_zeros_is_checked_under_the_key_it_is_written_to() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    // SECOND reads the shard under the text of the id of all zeros as its directory, which is where the write puts its bytes
    let record = record_of(setup, &[placed(info(SECOND, 200), NIL)]);
    assert!(format.with_renamed_version(&record, &inline(NIL, 300, 7), false).is_err());
    // the null version by its name is written under another key, which nobody reads
    assert!(format.with_renamed_version(&record, &inline("null", 300, 7), false).is_ok());
}

/// A record whose null version is of the first form, with the versions after it.
fn legacy_record(setup: XlMetaSettings, later: &[FileInfo]) -> Vec<u8> {
    let mut legacy = XlMetaV1Object::default();
    legacy.version = "1.0.1".into();
    legacy.format = "xl".into();
    legacy.stat = StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(50, 0), ..Default::default() };
    legacy.erasure = info(FIRST, 1).erasure;
    legacy.erasure.algorithm = "ReedSolomon".into();
    legacy.parts = vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }];
    legacy.data_dir = "legacy".into();
    let mut server = XlMetaV2::with_settings(setup);
    server.add_legacy(legacy).unwrap();
    for file_info in later {
        server.add_version(file_info.clone()).unwrap();
    }
    server.append_to(Vec::new()).unwrap()
}

/// The body of a version of the first form that names itself by `text`: the server writes the id of the null version there.
fn named(body: &[u8], text: &str) -> Vec<u8> {
    let key = b"\xa9VersionID\xa4null";
    let at = body.windows(key.len()).position(|window| window == key).unwrap();
    let mut value = if text.len() < 32 { vec![0xa0 | text.len() as u8] } else { vec![0xd9, text.len() as u8] };
    value.extend_from_slice(text.as_bytes());
    [&body[..at + 10], &value, &body[at + key.len()..]].concat()
}

#[test]
fn the_shard_under_the_id_of_a_body_stays_where_a_version_of_the_first_form_names_itself_by_that_id() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let upper = MIXED.to_uppercase();
    for (named_by, stays) in [(MIXED, true), (upper.as_str(), true), ("another text", false), ("", false)] {
        let record = legacy_record(setup, &[apart(THIRD, 200)]);
        let mut journal = format.decode(&record).unwrap();
        // the version listed under THIRD holds the body of MIXED, and keeps a shard under that id
        let listed = journal.versions.iter_mut().find(|entry| entry.listed.id == id_of(THIRD)).unwrap();
        if let Version::Object(body) = &mut listed.version {
            body.id = id_of(MIXED);
        }
        let first_form = journal.versions.iter_mut().find_map(|entry| match &mut entry.version {
            Version::Legacy(legacy) => Some(legacy),
            _ => None,
        });
        let legacy = first_form.unwrap();
        legacy.body = named(&legacy.body, named_by);
        format.set_inline_shard(&mut journal, id_of(MIXED), vec![9; 3]);
        let deleted = format.without_versions(&format.encode(&journal).unwrap(), &[removal(THIRD)], false).unwrap();
        let after = format.decode(&deleted.record.unwrap()).unwrap();
        assert_eq!(after.inline.iter().any(|item| item.key == MIXED.as_bytes()), stays, "named {named_by:?}");
    }
}

#[test]
fn a_marker_is_not_listed_under_the_id_of_its_body_where_another_version_is() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[marker_info(FIRST, 100), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    let listed = journal.versions.iter_mut().find(|entry| entry.listed.id == id_of(FIRST)).unwrap();
    if let Version::DeleteMarker(body) = &mut listed.version {
        body.id = id_of(SECOND);
    }
    let both = format.encode(&journal).unwrap();
    // the state of the purge of the marker is recorded where it stays
    let mut marking = removal(FIRST);
    marking.mark_deleted = true;
    assert!(format.without_versions(&both, &[marking.clone()], false).is_err());
    // where nobody else has the id of the body, the marker is listed under it
    journal.versions.retain(|entry| entry.listed.id == id_of(FIRST));
    let alone = format.encode(&journal).unwrap();
    assert!(format.without_versions(&alone, &[marking], false).is_ok());
}
