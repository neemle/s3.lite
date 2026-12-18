//! Content held by a tier: the free version that tracks it, the object that moves there, and the copy that was restored to
//! the drive.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfo, StorageError};

use super::deleting::{OTHER_DIR, apart, inline, placed};
use super::deleting_support::{
    delete_alike, record_of, removal, removal_of_tiered, server_delete, skipping_free_version, tiered,
};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, server_update, settings};
use crate::drive_format;

const FREE: &str = "66666666-6666-4666-8666-666666666666";

fn moving(id: &str) -> FileInfo {
    let mut found = removal(id);
    found.transition_status = "complete".to_string();
    found.transitioned_obj_name = "moved-name".to_string();
    found.transition_version_id = "moved-version".to_string();
    found.transition_tier = "ARCHIVE".to_string();
    found
}

fn deleted(mut file_info: FileInfo) -> FileInfo {
    file_info.deleted = true;
    file_info.mod_time = marker_info(THIRD, 400).mod_time;
    file_info
}

#[test]
fn an_object_of_a_tier_leaves_a_free_version_where_it_is_removed() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]);
        let apart_record = record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]);
        for (case, asked) in [
            ("removed", removal_of_tiered(FIRST, FREE)),
            ("removed without tracking", skipping_free_version(removal(FIRST))),
            ("removed under a marker", deleted(removal_of_tiered(FIRST, FREE))),
            ("moved", moving(FIRST)),
            ("moved under a marker", deleted(moving(FIRST))),
        ] {
            delete_alike(setup, &record, std::slice::from_ref(&asked), false, case);
            delete_alike(setup, &apart_record, std::slice::from_ref(&asked), false, case);
            delete_alike(setup, &apart_record, std::slice::from_ref(&asked), true, case);
        }
        let alone = record_of(setup, &[tiered(FIRST, 100)]);
        delete_alike(setup, &alone, &[removal_of_tiered(FIRST, FREE)], false, "the only version");
    }
}

#[test]
fn an_object_that_is_not_of_a_tier_leaves_no_free_version() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(FIRST, 100), info(SECOND, 200)]);
    delete_alike(setup, &record, &[removal_of_tiered(FIRST, FREE)], false, "free id asked for");
    delete_alike(setup, &record, &[removal_of_tiered(FIRST, "no uuid")], false, "free id that is no id");
    delete_alike(setup, &record, &[moving(FIRST)], false, "moved to a tier");
    delete_alike(setup, &record, &[deleted(moving(FIRST))], false, "moved under a marker");
}

#[test]
fn an_object_that_moves_loses_its_inline_marker_and_data() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(setup, &[inline(FIRST, 100, 1), placed(inline(SECOND, 200, 2), OTHER_DIR)]);
        delete_alike(setup, &record, &[moving(FIRST)], false, "moved");
        delete_alike(setup, &record, &[moving(FIRST), moving(SECOND)], false, "both moved");
        let again = record_of(setup, &[tiered(FIRST, 100), placed(inline(SECOND, 200, 2), OTHER_DIR)]);
        delete_alike(setup, &again, &[moving(FIRST)], false, "moved again");
        delete_alike(setup, &again, &[removal_of_tiered(FIRST, FREE)], false, "removed");
    }
}

#[test]
fn a_failure_to_track_the_content_is_told_where_the_data_goes_with_the_version() {
    let setup = settings(MetaPrefix::S3lite, 2);
    let apart_record = record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]);
    let asked = deleted(removal_of_tiered(FIRST, FREE));
    delete_alike(setup, &apart_record, std::slice::from_ref(&asked), false, "data of its own");
}

#[test]
fn a_free_version_is_deleted_only_as_the_free_version_of_the_content_it_tracks() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200), marker_info(THIRD, 300)]);
        let (left, _) = server_delete(setup, &record, &[removal_of_tiered(FIRST, FREE)], false).unwrap();
        let record = left.unwrap();
        let freed = |change: fn(&mut FileInfo)| {
            let mut asked = removal(FREE);
            asked.set_tier_free_version();
            asked.transition_tier = "COLD".to_string();
            asked.transitioned_obj_name = "tiered-name".to_string();
            asked.transition_version_id = "tier-version".to_string();
            change(&mut asked);
            asked
        };
        let cases: [(&str, fn(&mut FileInfo)); 7] = [
            ("the same content", |_| {}),
            ("another tier", |asked| asked.transition_tier = "OTHER".to_string()),
            ("another name", |asked| asked.transitioned_obj_name = "other".to_string()),
            ("another version", |asked| asked.transition_version_id = "other".to_string()),
            ("another id", |asked| asked.version_id = "99999999-9999-4999-8999-999999999999".to_string()),
            ("an object", |asked| asked.version_id = SECOND.to_string()),
            ("a marker that is no free version", |asked| asked.version_id = THIRD.to_string()),
        ];
        for (case, change) in cases {
            delete_alike(setup, &record, &[freed(change)], false, case);
            delete_alike(setup, &record, &[freed(change)], true, case);
        }
    }
}

fn restored(id: &str, seconds: i64, with_restore: bool) -> FileInfo {
    let mut found = tiered(id, seconds);
    if with_restore {
        for (key, value) in [
            ("x-amz-restore", "ongoing-request=\"false\", expiry-date=\"Fri, 21 Dec 2040 00:00:00 GMT\""),
            ("X-Amz-Restore-Expiry-Days", "3"),
            ("X-Amz-Restore-Request-Date", "Mon, 17 Dec 2040 00:00:00 GMT"),
            ("x-amz-meta-kept", "yes"),
        ] {
            found.metadata.insert(key.to_string(), value.to_string());
        }
    }
    found
}

fn expiry(id: &str) -> FileInfo {
    let mut found = removal(id);
    found.expire_restored = true;
    found
}

#[test]
fn the_restored_copy_of_a_tiered_object_is_expired_and_the_object_stays() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let held = record_of(setup, &[restored(FIRST, 100, true), restored(SECOND, 200, true)]);
        let alone = record_of(setup, &[restored(FIRST, 100, true)]);
        let bare = record_of(setup, &[restored(FIRST, 100, false)]);
        let plain = record_of(setup, &[info(FIRST, 100)]);
        let marked = record_of(setup, &[marker_info(FIRST, 100), info(SECOND, 200)]);
        for (case, record) in [("shared", &held), ("alone", &alone), ("bare", &bare), ("plain", &plain), ("marker", &marked)] {
            delete_alike(setup, record, &[expiry(FIRST)], false, case);
            delete_alike(setup, record, &[expiry(THIRD)], false, case);
            delete_alike(setup, record, &[expiry(THIRD)], true, case);
            delete_alike(setup, record, &[deleted(expiry(FIRST))], false, case);
        }
    }
}

#[test]
fn a_tiered_object_of_no_time_leaves_no_free_version() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let first = record_of(setup, &[tiered(FIRST, 100), info(SECOND, 200)]);
    let mut epoch = info(FIRST, 100);
    epoch.mod_time = s3lite_time::Timestamp::epoch();
    let record = server_update(setup, &first, &epoch).unwrap();
    delete_alike(setup, &record, &[removal_of_tiered(FIRST, FREE)], false, "removed");
    delete_alike(setup, &record, &[moving(FIRST)], false, "moved");
    // where no other version keeps the directory the server refuses the delete, and so does the codec
    let alone = server_update(setup, &record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]), &epoch).unwrap();
    delete_alike(setup, &alone, &[removal_of_tiered(FIRST, FREE)], false, "removed, its directory its own");
}

#[test]
fn a_free_version_that_cannot_be_named_refuses_the_delete_of_its_object() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[tiered(FIRST, 100), apart(SECOND, 200)]);
    let refused = crate::drive_format(setup)
        .without_versions(&record, &[removal_of_tiered(FIRST, "not a uuid")], false)
        .unwrap_err();
    assert!(refused.to_string().contains("invalid"), "{refused}");
}

#[test]
fn the_restored_copy_of_a_version_that_is_not_there_is_refused_by_name_even_where_missing_versions_are_skipped() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(SECOND, 200)]);
    let mut expiry = removal(FIRST);
    expiry.expire_restored = true;
    let missing = |error: &anyhow::Error| {
        matches!(error.downcast_ref::<StorageError>(), Some(StorageError::FileVersionNotFound))
    };
    let format = drive_format(setup);
    // a delete that is to leave a marker does not skip what is not there
    let mut marking = expiry.clone();
    marking.deleted = true;
    marking.mod_time = marker_info(THIRD, 400).mod_time;
    for skip in [false, true] {
        delete_alike(setup, &record, std::slice::from_ref(&marking), skip, "marking");
        let error = format.without_versions(&record, std::slice::from_ref(&marking), skip).unwrap_err();
        assert!(missing(&error), "skip {skip}: {error:#}");
    }
    delete_alike(setup, &record, std::slice::from_ref(&expiry), true, "skipped");
    let error = format.without_versions(&record, std::slice::from_ref(&expiry), false).unwrap_err();
    assert!(missing(&error), "{error:#}");
}
