//! A delete that only records the state of a replication or of a purge: what the server keeps of the version, the marker it
//! leaves, and when it does not leave the version at all.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{FileInfo, XlMetaSettings, XlMetaV2, XlMetaV1Object, StatInfo, ObjectPartInfo};

use super::deleting_support::{delete_alike, record_of, removal};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};

fn state(id: &str, deleted: bool, marked: bool, purge: &str, replication: &str) -> FileInfo {
    let mut found = removal(id);
    found.deleted = deleted;
    found.mark_deleted = marked;
    found.mod_time = Timestamp::from_secs_nanos(500, 0);
    found.replication_state.version_purge_status_internal = purge.to_string();
    found.replication_state.replication_status_internal = replication.to_string();
    found
}

#[test]
fn the_state_of_a_delete_decides_what_is_kept_removed_or_left_as_a_marker() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let shapes = [
        ("marker", record_of(setup, &[marker_info(FIRST, 100), info(SECOND, 200)])),
        ("object", record_of(setup, &[info(FIRST, 100), info(SECOND, 200)])),
        ("absent", record_of(setup, &[info(SECOND, 200)])),
        ("null marker", record_of(setup, &[marker_info("", 100), info(SECOND, 200)])),
        ("null object", record_of(setup, &[info("", 100), info(SECOND, 200)])),
    ];
    for (shape, record) in &shapes {
        for id in [FIRST, ""] {
            for (deleted, marked) in [(false, false), (false, true), (true, false), (true, true)] {
                for purge in ["", "PENDING", "COMPLETE", "FAILED"] {
                    for replication in ["", "PENDING", "COMPLETED", "REPLICA"] {
                        let asked = state(id, deleted, marked, purge, replication);
                        let case = format!("{shape} {id:?} deleted {deleted} marked {marked} purge {purge:?} {replication:?}");
                        delete_alike(setup, record, std::slice::from_ref(&asked), false, &case);
                        delete_alike(setup, record, std::slice::from_ref(&asked), true, &case);
                    }
                }
            }
        }
    }
}

#[test]
fn the_state_is_recorded_under_each_spelling_of_the_prefix() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let object = record_of(setup, &[info(FIRST, 100), marker_info(SECOND, 200)]);
        for id in [FIRST, SECOND] {
            let mut asked = state(id, false, true, "PENDING", "");
            asked.replication_state.reset_statuses_map.insert("arn1".to_string(), "reset;stamp".to_string());
            delete_alike(setup, &object, std::slice::from_ref(&asked), false, id);
            let mut replicated = state(id, true, false, "PENDING", "COMPLETED");
            replicated.replication_state.reset_statuses_map.insert("arn1".to_string(), "reset;stamp".to_string());
            delete_alike(setup, &object, std::slice::from_ref(&replicated), false, id);
        }
    }
}

#[test]
fn a_marker_without_entries_gets_the_state_in_a_map_of_its_own() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let mut bare = marker_info(FIRST, 100);
    bare.metadata.clear();
    let record = record_of(setup, &[bare]);
    delete_alike(setup, &record, &[state(FIRST, false, true, "", "")], false, "no entry to add");
    delete_alike(setup, &record, &[state(FIRST, false, true, "PENDING", "")], false, "an entry to add");
}

/// A record whose null version is of the first form, with the versions after it.
pub(super) fn with_legacy(setup: XlMetaSettings, later: &[FileInfo]) -> Vec<u8> {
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

#[test]
fn a_version_of_the_first_form_is_removed_with_its_data_directory() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = with_legacy(setup, &[info(FIRST, 100)]);
        let alone = with_legacy(setup, &[]);
        for (case, asked) in [
            ("removed", vec![removal("")]),
            ("removed by its name", vec![removal("null")]),
            ("a marker over it", vec![marker_info("", 300)]),
            ("an object beside it", vec![removal(FIRST)]),
            ("a version that is not there", vec![removal(THIRD)]),
            ("a marker of a version that is not there", vec![marker_info(THIRD, 300)]),
        ] {
            delete_alike(setup, &record, &asked, false, case);
            delete_alike(setup, &record, &asked, true, case);
            delete_alike(setup, &alone, &asked, false, case);
        }
        delete_alike(settings(prefix, 1), &alone, &[marker_info("", 300)], false, "a marker for it under a limit");
    }
}
