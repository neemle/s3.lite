//! The failures of the steps that take a commit back and that add a marker to the oldest forms: each call fails in turn.

use super::failures::sweep;
use super::fakes::{SYSTEM, marker, object, version};
use super::records::{id, mark};
use super::review::{commit, next_null};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DataDirId, DataDirectory, Deletion, DriveError, Location, ObjectDeletions, Version};

const LEGACY: &[u8] = b"{\"legacy\"}";

/// The drive of a sweep is of the first layout: the format record of one is copied over.
fn first_layout(rig: &Rig) {
    let first = Rig::first();
    std::fs::copy(first.path(&format!("{SYSTEM}/format.json")), rig.path(&format!("{SYSTEM}/format.json"))).unwrap();
}

fn file_of_the_oldest_form(rig: &Rig) {
    first_layout(rig);
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"one");
    rig.put("bucket/k/part.2", b"two");
}

fn batch(deletion: Deletion) -> Vec<ObjectDeletions> {
    vec![ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![deletion],
    }]
}

#[test]
fn a_marker_in_a_request_over_a_file_of_the_oldest_form_keeps_the_object() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", LEGACY);
    rig.put("bucket/k/part.1", b"old");
    let answer = rig.drive.delete_versions("bucket", batch(mark(1, false)), &live());
    assert_eq!(answer, [Ok(())]);
    assert!(!rig.exists("bucket/k/xl.json"));
    let old = rig.drive.read_version(at("k"), Some(id(0)), false).unwrap();
    assert!(matches!(old.version, Version::Legacy(_)));
    assert_eq!(rig.drive.read_version(at("k"), None, false).unwrap().versions, 2);
    assert!(rig.exists("bucket/k/part.1"));
}

#[test]
fn no_failure_of_a_marker_in_a_request_loses_the_object() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.delete_versions("bucket", batch(mark(1, false)), &live());
    };
    sweep(file_of_the_oldest_form, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
}

#[test]
fn a_failed_removal_of_a_file_of_the_oldest_form_is_answered() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.delete_versions("bucket", batch(super::records::remove(0)), &live());
    };
    sweep(file_of_the_oldest_form, act, |rig| {
        let _ = rig.drive.read_version(at("k"), None, false);
    });
}

#[test]
fn no_failure_of_a_marker_over_the_oldest_forms_loses_the_object() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.delete_version(at("k"), mark(1, false), &live());
    };
    sweep(file_of_the_oldest_form, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
    let text: fn(&Rig) = |rig| {
        rig.put("bucket/k/xl.meta", LEGACY);
        rig.put("bucket/k/part.1", b"one");
    };
    sweep(text, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
}

fn two_commits(rig: &Rig) {
    commit(rig, "k", version(0, 10), false, &live()).unwrap();
    let replaced = commit(rig, "k", next_null(), false, &live()).unwrap();
    assert_eq!(replaced, Some(DataDirectory::Id(DataDirId([100; 16]))));
}

fn take_back(rig: &Rig, restore: DataDirectory) {
    let undo = Deletion::Remove {
        id: id(0),
        restore: Some(restore),
        free_version: None,
    };
    let _ = rig.drive.delete_version(at("k"), undo, &live());
}

#[test]
fn no_failure_of_taking_a_commit_back_loses_the_object() {
    let act: fn(&Rig) = |rig| take_back(rig, DataDirectory::Id(DataDirId([100; 16])));
    sweep(two_commits, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
}

fn over_the_oldest_form(rig: &Rig) {
    file_of_the_oldest_form(rig);
    let replaced = commit(rig, "k", version(0, 20), false, &live()).unwrap();
    assert_eq!(replaced, Some(DataDirectory::Named(b"legacy".to_vec())));
}

#[test]
fn no_failure_of_taking_a_commit_over_the_oldest_form_back_loses_the_object() {
    let act: fn(&Rig) = |rig| take_back(rig, DataDirectory::Named(b"legacy".to_vec()));
    sweep(over_the_oldest_form, act, |rig| {
        let _ = rig.drive.read_version(at("k"), None, false);
    });
}

#[test]
fn a_walk_that_starts_in_the_directory_of_a_file_of_the_oldest_form_reports_it_on_the_first_layout_only() {
    let first = Rig::first();
    first.put("bucket/a/xl.json", LEGACY);
    assert_eq!(super::oldest::listed_from(&first, "a"), [("a".to_string(), true)]);
    let other = Rig::new();
    other.put("bucket/a/xl.json", LEGACY);
    assert_eq!(super::oldest::listed_from(&other, "a"), []);
}

#[test]
fn a_record_of_a_form_nobody_knows_is_neither_updated_nor_cleaned() {
    let rig = Rig::new();
    rig.put("bucket/k/xl.meta", b"not a record");
    assert_eq!(rig.drive.update_version(at("k"), version(1, 10), true, &live()), Err(DriveError::VersionNotFound));
    assert_eq!(rig.drive.remove_unreferenced(at("k"), &live()), Ok(()));
    assert_eq!(std::fs::read(rig.path("bucket/k/xl.meta")).unwrap(), b"not a record");
}

/// Runs `act` once for every call it makes, each time with the caller giving up after that call.
fn give_up_at_each_call(setup: fn(&Rig), act: fn(&Rig, &std::sync::atomic::AtomicBool), check: fn(&Rig)) {
    for calls in 0.. {
        let rig = Rig::new();
        setup(&rig);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        *rig.files.trip.lock().unwrap() = Some((calls, cancel.clone()));
        act(&rig, &cancel);
        let gave_up = cancel.load(std::sync::atomic::Ordering::SeqCst);
        *rig.files.trip.lock().unwrap() = None;
        check(&rig);
        if !gave_up {
            break;
        }
    }
}

#[test]
fn a_commit_that_is_given_up_at_any_call_leaves_the_object_as_it_was() {
    let act: fn(&Rig, &std::sync::atomic::AtomicBool) = |rig, cancel| {
        let _ = commit(rig, "k", next_null(), false, cancel);
    };
    give_up_at_each_call(|rig| { commit(rig, "k", version(0, 10), false, &live()).unwrap(); }, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
}

#[test]
fn an_undo_that_is_given_up_at_any_call_leaves_the_object_readable() {
    let act: fn(&Rig, &std::sync::atomic::AtomicBool) = |rig, cancel| {
        let undo = Deletion::Remove {
            id: id(0),
            restore: Some(DataDirectory::Id(DataDirId([100; 16]))),
            free_version: None,
        };
        let _ = rig.drive.delete_version(at("k"), undo, cancel);
    };
    give_up_at_each_call(two_commits, act, |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    });
}

fn a_directory_of_files_of_the_oldest_form(rig: &Rig) {
    first_layout(rig);
    rig.put("bucket/a/xl.json", LEGACY);
    rig.put("bucket/b/c/xl.json", LEGACY);
    rig.put("bucket/d/xl.meta", LEGACY);
}

#[test]
fn no_failure_of_a_walk_over_the_oldest_forms_is_unanswered() {
    let act: fn(&Rig) = |rig| {
        let _ = super::oldest::walked(rig, "");
    };
    sweep(a_directory_of_files_of_the_oldest_form, act, |_| {});
}

#[test]
fn no_failure_of_the_read_of_a_small_version_is_unanswered() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.read_version(at("k"), Some(id(0)), true);
    };
    sweep(|rig| { commit(rig, "k", version(0, 10), false, &live()).unwrap(); }, act, |_| {});
}

#[test]
fn the_record_of_a_text_that_does_not_parse_is_not_handed_out() {
    let rig = Rig::first();
    rig.put("bucket/k/xl.json", b"{broken");
    assert_eq!(rig.drive.read_record(at("k"), false), Err(DriveError::FileCorrupt));
}

#[test]
fn no_failure_of_a_marker_that_takes_the_place_of_a_version_loses_the_object() {
    let act: fn(&Rig) = |rig| {
        let over = Deletion::Mark {
            marker: marker(0, 50),
            create: false,
            free_version: Some(id(77)),
        };
        let _ = rig.drive.delete_version(at("k"), over, &live());
    };
    let check: fn(&Rig) = |rig| {
        assert!(rig.drive.read_version(at("k"), None, false).is_ok());
    };
    sweep(file_of_the_oldest_form, act, check);
    sweep(|rig| rig.put("bucket/k/xl.meta", LEGACY), act, check);
}

#[test]
fn no_failure_of_a_first_commit_on_the_first_layout_is_unanswered() {
    let act: fn(&Rig) = |rig| {
        let _ = commit(rig, "k", version(0, 10), false, &live());
    };
    sweep(first_layout, act, |_| {});
}

#[test]
fn no_failure_of_the_removal_of_a_tree_without_a_trash_directory_is_unanswered() {
    let setup: fn(&Rig) = |rig| {
        rig.put("bucket/d/f", b"x");
        std::fs::remove_dir_all(rig.path(&format!("{SYSTEM}/tmp/.trash"))).unwrap();
    };
    let act: fn(&Rig) = |rig| {
        let how = s3lite_stored_model::Removing {
            recursive: true,
            immediate: false,
        };
        let _ = rig.drive.delete_path(at("d"), how);
    };
    sweep(setup, act, |_| {});
}

#[test]
fn a_count_of_shards_no_set_can_have_is_a_damaged_small_version() {
    let rig = Rig::new();
    let mut huge = object(1, 10, 10);
    huge.erasure.data_shards = 300;
    rig.write("k", Version::Object(Box::new(huge)));
    assert_eq!(rig.drive.read_version(at("k"), Some(id(1)), true).map(|_| ()), Err(DriveError::FileCorrupt));
}

#[test]
fn a_path_below_the_system_directory_of_another_volume_is_looked_at_link_by_link() {
    let rig = Rig::new();
    let below = format!("{SYSTEM}/x");
    assert_eq!(rig.drive.read_all(Location::new("bucket", &below)), Err(DriveError::FileNotFound));
}

#[test]
fn the_layout_of_a_drive_is_read_again_when_its_format_record_changes() {
    let rig = Rig::new();
    assert_eq!(rig.drive.first_layout(), Ok(false));
    assert_eq!(rig.drive.first_layout(), Ok(false));
    let first = Rig::first();
    let record = std::fs::read(first.path(&format!("{SYSTEM}/format.json"))).unwrap();
    rig.put(&format!("{SYSTEM}/format.json"), &record);
    assert_eq!(rig.drive.first_layout(), Ok(true));
}

#[test]
fn only_the_parts_come_back_from_the_converted_directory_when_a_commit_is_taken_back() {
    let rig = Rig::first();
    file_of_the_oldest_form(&rig);
    let replaced = commit(&rig, "k", version(0, 20), false, &live()).unwrap();
    rig.put("bucket/k/legacy/junk", b"x");
    take_back(&rig, replaced.unwrap());
    assert!(rig.exists("bucket/k/part.1") && rig.exists("bucket/k/part.2"));
    assert!(!rig.exists("bucket/k/junk"));
}
