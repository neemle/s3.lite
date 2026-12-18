//! The codec deletes versions from a record as the server's code does: the same record and the same data directories for
//! the same deletes, and the same words when a delete is refused.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::InlineData;
use s3lite_types::cmd::FileInfo;

use super::deleting_support::{delete_alike, record_of, removal};
use super::writing_support::{DIR, FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};
use crate::drive_format;

pub(super) const OTHER_DIR: &str = "55555555-5555-4555-8555-555555555555";

pub(super) const NULL_DIR: &str = "66666666-6666-4666-8666-666666666666";
pub(super) const THIRD_DIR: &str = "77777777-7777-4777-8777-777777777777";

/// The version with the data directory `dir`, for a record whose versions do not share what a test is not about.
pub(super) fn placed(mut found: FileInfo, dir: &str) -> FileInfo {
    found.data_dir = dir.to_string();
    found
}

pub(super) fn apart(id: &str, seconds: i64) -> FileInfo {
    let mut found = info(id, seconds);
    found.data_dir = OTHER_DIR.to_string();
    found
}

pub(super) fn inline(id: &str, seconds: i64, shard: u8) -> FileInfo {
    let mut found = info(id, seconds);
    found.data = Some(vec![shard; 3]);
    found.metadata.insert("x-s3lite-internal-inline-data".to_string(), "true".to_string());
    found
}

fn both(setup: s3lite_types::cmd::XlMetaSettings, record: &[u8], infos: &[FileInfo], case: &str) {
    delete_alike(setup, record, infos, false, case);
    delete_alike(setup, record, infos, true, case);
}

#[test]
fn versions_are_removed_with_the_data_directories_they_leave() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(setup, &[info(FIRST, 100), info(SECOND, 200), apart(THIRD, 300)]);
        let ask = |ids: &[&str]| ids.iter().map(|id| removal(id)).collect::<Vec<_>>();
        both(setup, &record, &ask(&[FIRST]), "a directory that another version holds");
        both(setup, &record, &ask(&[SECOND]), "the other holder");
        both(setup, &record, &ask(&[FIRST, SECOND]), "both holders");
        both(setup, &record, &ask(&[THIRD]), "a directory of its own");
        both(setup, &record, &ask(&[FIRST, SECOND, THIRD]), "every version");
        both(setup, &record, &ask(&[THIRD, FIRST, FIRST]), "a version twice");
        both(setup, &record, &[], "nothing");
    }
}

#[test]
fn the_null_version_is_asked_for_by_either_name() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info("", 100), info(FIRST, 200)]);
    for id in ["", "null"] {
        both(setup, &record, &[removal(id)], id);
        both(setup, &record, &[removal(id), removal(FIRST)], id);
    }
}

#[test]
fn the_last_version_leaves_no_record() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        both(setup, &record_of(setup, &[info(FIRST, 100)]), &[removal(FIRST)], "an object");
        both(setup, &record_of(setup, &[marker_info(FIRST, 100)]), &[removal(FIRST)], "a marker");
    }
}

#[test]
fn a_version_that_is_not_there_is_skipped_or_refused_as_asked() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(FIRST, 100), marker_info(SECOND, 200)]);
    both(setup, &record, &[removal(THIRD)], "unknown");
    both(setup, &record, &[removal("not-a-uuid")], "no uuid");
    both(setup, &record, &[removal(THIRD), removal(FIRST)], "unknown first");
    both(setup, &record, &[removal(FIRST), removal(THIRD)], "unknown last");
    both(setup, &record, &[removal("")], "no null version");
}

#[test]
fn a_delete_that_leaves_a_marker_adds_it_where_no_version_is_found() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(setup, &[info(FIRST, 100)]);
        both(setup, &record, &[marker_info(THIRD, 300)], "a marker of a new version");
        both(setup, &record, &[marker_info("", 300)], "a marker of the null version");
        both(setup, &record, &[marker_info(THIRD, 50)], "a marker older than the object");
        let mut zero = marker_info(THIRD, 300);
        zero.mod_time = Timestamp::default();
        both(setup, &record, &[zero], "a marker of no time");
        both(setup, &record, &[marker_info(FIRST, 300)], "a marker of a version that is an object");
        let limited = settings(prefix, 1);
        both(limited, &record, &[marker_info(THIRD, 300)], "a marker over the limit");
        both(limited, &record, &[removal(FIRST), marker_info(THIRD, 300)], "a marker after a removal");
    }
}

#[test]
fn the_inline_data_of_a_version_goes_with_it() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(
            setup,
            &[
                inline(FIRST, 100, 1),
                placed(inline(SECOND, 200, 2), OTHER_DIR),
                placed(inline("", 300, 3), NULL_DIR),
                placed(info(THIRD, 50), THIRD_DIR),
            ],
        );
        for ids in [vec![FIRST], vec![SECOND], vec![""], vec!["null"], vec![FIRST, SECOND, ""], vec![THIRD]] {
            let infos: Vec<FileInfo> = ids.iter().map(|id| removal(id)).collect();
            both(setup, &record, &infos, &format!("{ids:?}"));
        }
        let only = record_of(setup, &[inline(FIRST, 100, 1)]);
        both(setup, &only, &[removal(FIRST)], "the only inline version");
        both(setup, &only, &[marker_info(FIRST, 300)], "a marker over it");
    }
}

#[test]
fn the_inline_data_kept_under_the_data_directory_goes_with_the_version_as_well() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let format = drive_format(setup);
    let record = record_of(setup, &[inline(FIRST, 100, 1), apart(SECOND, 200)]);
    let mut journal = format.decode(&record).unwrap();
    assert_eq!(journal.inline.len(), 1, "the version keeps its data under its own id");
    journal.inline.push(InlineData { key: DIR.as_bytes().to_vec(), shard: vec![9; 3] });
    let record = format.encode(&journal).unwrap();
    let deleted = format.without_versions(&record, &[removal(FIRST)], false).unwrap();
    assert_eq!(deleted.data_dirs, vec![DIR.to_string()]);
    let left = format.decode(&deleted.record.unwrap()).unwrap();
    assert!(left.inline.is_empty(), "the key of the version and the key of its data directory both go: {:?}", left.inline);
}
