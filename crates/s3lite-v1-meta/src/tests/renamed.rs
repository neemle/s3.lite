//! The codec adds the version of a rename into place to the record of the destination as the server's code does: the
//! same record, the same old data directory, and the same words when it is refused.
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{FileInfo, StorageError, XlMetaSettings, XlMetaV2};

use super::deleting::{OTHER_DIR, THIRD_DIR, apart, inline, placed};
use super::deleting_state::with_legacy;
use super::deleting_support::{record_of, removal_of_tiered, skipping_free_version, tiered};
use super::support::{file, pieces};
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};
use crate::drive_format;

pub(super) const FREE: &str = "66666666-6666-4666-8666-666666666666";

/// The rename as the drive made it with the server's code only.
pub(super) fn server_rename(
    settings: XlMetaSettings,
    record: &[u8],
    file_info: &FileInfo,
    healing: bool,
) -> anyhow::Result<(Vec<u8>, String, usize)> {
    let mut server = XlMetaV2::with_settings(settings);
    if !record.is_empty() {
        server.load(record)?;
    }
    let requested = if file_info.version_id.is_empty() { "null" } else { file_info.version_id.as_str() };
    if file_info.version_id.is_empty() && !file_info.is_restore_obj_req() && !file_info.healing() {
        let _ = server.add_free_version(file_info.clone());
    }
    let mut old_data_dir = String::new();
    if let Ok((_, version)) = server.find_version_str(requested) {
        let data_dir = version.get_data_dir();
        let held = !data_dir.is_empty() && server.shared_data_dir_count_str(requested, &data_dir) == 0;
        if held && !healing {
            old_data_dir = data_dir.clone();
            server.data.remove(&[requested, &data_dir]);
        }
    }
    server.add_version(file_info.clone())?;
    let versions = server.versions.len();
    Ok((server.append_to(Vec::new())?, old_data_dir, versions))
}

pub(super) fn rename_alike(setup: XlMetaSettings, record: &[u8], file_info: &FileInfo, healing: bool, case: &str) {
    let expected = server_rename(setup, record, file_info, healing);
    let found = drive_format(setup).with_renamed_version(record, file_info, healing);
    match (expected, found) {
        (Ok((record, old_data_dir, versions)), Ok(renamed)) => {
            assert_eq!(renamed.record, record, "{case}: the record");
            assert_eq!(renamed.old_data_dir, old_data_dir, "{case}: the old data directory");
            assert_eq!(renamed.versions, versions, "{case}: the versions");
        }
        (Err(expected), Err(found)) => assert_eq!(found.to_string(), expected.to_string(), "{case}"),
        (expected, found) => panic!("{case}: the server {expected:?}, the codec {found:?}"),
    }
}

pub(super) fn both(setup: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) {
    rename_alike(setup, record, file_info, false, case);
    rename_alike(setup, record, file_info, true, case);
}

#[test]
fn a_version_is_renamed_into_place_with_the_data_directory_it_leaves() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let shared = record_of(setup, &[info(FIRST, 100), info(SECOND, 200)]);
        let apart_record = record_of(setup, &[apart(FIRST, 100), info(SECOND, 200)]);
        let nulls = record_of(setup, &[info("", 100), info(SECOND, 200)]);
        for (case, record) in [("shared", &shared), ("apart", &apart_record), ("null", &nulls), ("none", &Vec::new())] {
            for id in [FIRST, SECOND, THIRD, "", "null", "no uuid"] {
                both(setup, record, &info(id, 300), &format!("{case} {id:?}"));
                both(setup, record, &apart(id, 300), &format!("{case} {id:?} apart"));
                both(setup, record, &marker_info(id, 300), &format!("{case} {id:?} marker"));
            }
        }
    }
}

#[test]
fn the_inline_data_of_a_version_that_is_replaced_is_dropped_with_it() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let record = record_of(
            setup,
            &[inline(FIRST, 100, 1), placed(inline("", 200, 2), OTHER_DIR), placed(info(SECOND, 50), THIRD_DIR)],
        );
        for id in [FIRST, "", "null", SECOND] {
            both(setup, &record, &inline(id, 300, 9), &format!("inline over {id:?}"));
            both(setup, &record, &apart(id, 300), &format!("data on the drive over {id:?}"));
        }
    }
}

#[test]
fn a_marker_a_version_of_the_first_form_and_the_limit_of_versions_are_handled_as_by_the_server() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let marked = record_of(setup, &[marker_info(FIRST, 100), info(SECOND, 200)]);
    both(setup, &marked, &info(FIRST, 300), "a marker replaced");
    let legacy = with_legacy(setup, &[info(FIRST, 100)]);
    both(setup, &legacy, &info("", 300), "the null version of the first form replaced");
    both(setup, &legacy, &info(FIRST, 300), "an object beside it replaced");
    let limited = settings(MetaPrefix::S3lite, 2);
    let two = record_of(limited, &[info(FIRST, 100), info(SECOND, 200)]);
    both(limited, &two, &info(THIRD, 300), "over the limit");
    both(limited, &two, &info(FIRST, 300), "at the limit");
}

#[test]
fn the_content_of_a_tier_the_null_version_held_is_tracked_by_a_free_version() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let held = record_of(setup, &[tiered("", 100), info(SECOND, 200)]);
        let apart_held = record_of(setup, &[tiered("", 100), apart(SECOND, 200)]);
        let mut restoring = removal_of_tiered("", FREE);
        restoring.metadata.insert(
            "x-amz-restore".to_string(),
            r#"ongoing-request="false", expiry-date="Wed, 01 Jan 2031 00:00:00 GMT""#.to_string(),
        );
        let mut healing = removal_of_tiered("", FREE);
        healing.set_healing();
        for (case, asked) in [
            ("overwritten", with(removal_of_tiered("", FREE))),
            ("not tracked", skipping_free_version(with(removal_of_tiered("", FREE)))),
            ("restored", with(restoring)),
            ("healed", with(healing)),
            ("another version", with(removal_of_tiered(FIRST, FREE))),
        ] {
            for record in [&held, &apart_held] {
                both(setup, record, &asked, case);
            }
        }
        let limited = settings(prefix, 2);
        let full = record_of(limited, &[tiered("", 100), info(SECOND, 200)]);
        // the server goes on without the free version and leaves the content of the tier with nothing that tracks it; a
        // record that is full has no room for it, and the rename says so
        assert!(server_rename(limited, &full, &with(removal_of_tiered("", FREE)), false).is_ok());
        let error = drive_format(limited).with_renamed_version(&full, &with(removal_of_tiered("", FREE)), false).unwrap_err();
        assert!(matches!(error.downcast_ref::<StorageError>(), Some(StorageError::MaxVersionsExceeded)), "{error:#}");
    }
}

/// The write of a version over what the delete asks for: the version and its metadata.
pub(super) fn with(mut file_info: FileInfo) -> FileInfo {
    let mut found = info(&file_info.version_id, 300);
    found.metadata.extend(file_info.metadata.drain());
    found
}

#[test]
fn a_version_that_cannot_be_read_is_left_alone_and_a_record_that_cannot_be_loaded_is_refused() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(SECOND, 200), info(FIRST, 100)]);
    let mut entries = pieces(&record);
    entries[1].1 = vec![0xc1];
    let broken = file(3, 3, &entries);
    both(setup, &broken, &info(FIRST, 300), "an unreadable version replaced");
    both(setup, &broken, &info(THIRD, 300), "another version added");
    let mut cut = record.clone();
    cut.truncate(cut.len() - 3);
    // the drive drops a record that cannot be decoded before it renames into it, so only that both refuse is held
    for (case, unreadable) in [("a record that is cut", &cut[..]), ("a record of no form", &b"not a record"[..])] {
        assert!(server_rename(setup, unreadable, &info(THIRD, 300), false).is_err(), "{case}: the server");
        let found = drive_format(setup).with_renamed_version(unreadable, &info(THIRD, 300), false);
        assert!(found.is_err(), "{case}: the codec");
    }
}

#[test]
fn a_tiered_object_of_no_time_has_no_data_directory_to_hand_back() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let first = record_of(setup, &[info(FIRST, 100)]);
    let mut epoch = info(FIRST, 100);
    epoch.mod_time = s3lite_time::Timestamp::epoch();
    let record = super::writing_support::server_update(setup, &first, &epoch).unwrap();
    both(setup, &record, &info(FIRST, 300), "replaced");
}

#[test]
fn a_free_version_that_cannot_be_named_refuses_the_rename_that_would_lose_the_content_of_the_tier() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let held = record_of(setup, &[tiered("", 100), info(SECOND, 200)]);
    let asked = with(removal_of_tiered("", "not a uuid"));
    // the server panics on such an id; the codec says why the content of the tier would be left with nothing that tracks it
    assert!(drive_format(setup).with_renamed_version(&held, &asked, false).is_err());
}

#[test]
fn an_unreadable_null_version_is_replaced_as_the_server_replaces_it() {
    let setup = settings(MetaPrefix::S3lite, i64::MAX);
    let record = record_of(setup, &[info(SECOND, 200), info("", 100)]);
    let mut entries = pieces(&record);
    entries[1].1 = vec![0xc1];
    let broken = file(3, 3, &entries);
    both(setup, &broken, &info("", 300), "the null version replaced");
    both(setup, &broken, &info(THIRD, 300), "another version added");
}
