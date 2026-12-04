//! The plain directory calls of the drive: what a listing names, what it leaves out, what it refuses, and how far a
//! mkdir-all walks before it gives up. The files are real - a symbolic link naming itself, a link whose target walks
//! into a file, a named pipe - because the type of an entry is exactly what these calls decide on.
use anyhow::anyhow;
use crate::cmd::os_unix::{global_sync, list_entries, os_mkdir_all, read_dir_fn};
use crate::prelude::Error;
use crate::host::{DefaultXlStorageHost, OsCall};
use crate::host_faults_tests::{FaultPlan, FaultyHost};
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::storage_errors::StorageError;
use std::path::PathBuf;
use super::*;

/// The directory of this test, removed again when the test ends.
struct UnitDir {
    dir: PathBuf,
}

impl UnitDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("s3lite-xl-unix-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        UnitDir { dir }
    }

    fn path(&self) -> String {
        self.dir.to_str().unwrap().to_string()
    }

    fn child(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for UnitDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The errno an error carries, for the errors that pass through unchanged.
fn carried_errno(err: &Error) -> Option<i32> {
    s3lite_errkit::find::<_, std::io::Error>(err).and_then(std::io::Error::raw_os_error)
}

#[test]
fn a_listing_names_regular_files_and_directories_and_leaves_out_what_is_neither_one_nor_the_other() {
    let temp = UnitDir::new("listing");
    let host = DefaultXlStorageHost::new();
    std::fs::write(temp.child("plain"), b"x").unwrap();
    std::fs::create_dir(temp.child("sub")).unwrap();
    std::os::unix::fs::symlink("plain", temp.child("to-file")).unwrap();
    std::os::unix::fs::symlink("sub", temp.child("to-dir")).unwrap();
    std::os::unix::fs::symlink("gone", temp.child("to-nothing")).unwrap();
    std::os::unix::fs::symlink("loop", temp.child("loop")).unwrap();
    let pipe = std::ffi::CString::new(temp.child("pipe")).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o644) }, 0, "a named pipe was made");

    let mut entries = list_entries(&host, &temp.path(), None).unwrap();
    entries.sort();
    assert_eq!(
        entries,
        vec![String::new(), "plain".to_string(), "sub/".to_string(), "to-file".to_string()],
        "a link to a file is listed as the regular file it stands for, a named pipe is named empty, and a link to a \
         directory or to nothing at all is left out of the listing",
    );
}

#[test]
fn a_listing_of_an_entry_whose_target_cannot_be_walked_into_keeps_the_answer_of_the_file_system() {
    let temp = UnitDir::new("badlink");
    let host = DefaultXlStorageHost::new();
    std::fs::write(temp.child("file"), b"x").unwrap();
    std::os::unix::fs::symlink("file/inside", temp.child("bad")).unwrap();

    assert!(std::fs::read_dir(temp.path()).is_ok(), "the directory itself can be read");
    let error = list_entries(&host, &temp.path(), None).unwrap_err();

    assert!(
        s3lite_errkit::has(&error, &StorageError::FileNotFound),
        "the entry whose target cannot be walked into ends the listing as a missing file: {error:#}"
    );
}

#[test]
fn reading_a_directory_ignores_a_missing_one_and_keeps_the_error_of_any_other_failure() {
    let temp = UnitDir::new("readdirfn");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("loop", temp.child("loop")).unwrap();

    let mut visited = 0;
    read_dir_fn(&host, &temp.child("not-there"), |_name, _mode| { visited += 1; Ok(()) }).unwrap();
    assert_eq!(visited, 0, "a directory that is not there is not an error");

    let error = read_dir_fn(&host, &temp.child("loop"), |_name, _mode| Ok(())).unwrap_err();
    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a directory the file system cannot walk into is: {error:#}");
}

#[test]
fn reading_a_directory_stops_at_the_entry_that_answers_done_for_now() {
    let temp = UnitDir::new("donefor");
    let host = DefaultXlStorageHost::new();
    for name in ["a", "b", "c"] {
        std::fs::write(temp.child(name), b"x").unwrap();
    }

    let mut stopped = Vec::new();
    read_dir_fn(&host, &temp.path(), |name, _mode| { stopped.push(name); Err(StorageError::DoneForNow.into()) }).unwrap();
    assert_eq!(stopped.len(), 1, "DoneForNow ends the walk and is not an error of the read");

    let mut other = 0;
    read_dir_fn(&host, &temp.path(), |_name, _mode| { other += 1; Err(anyhow!("the visitor failed")) }).unwrap();
    assert_eq!(other, 3, "any other answer of the visitor keeps the walk going and is not an error either");
}

#[test]
fn a_parent_that_cannot_be_made_fails_the_mkdir_all_before_it_reaches_the_directory_it_wants() {
    let temp = UnitDir::new("mkdirall");
    let host = DefaultXlStorageHost::new();
    std::fs::write(temp.child("file"), b"x").unwrap();

    let error = os_mkdir_all(&host, &temp.child("file/inside/deeper"), FileMode(0o755), "").unwrap_err();

    assert_eq!(carried_errno(&error), Some(libc::ENOTDIR), "the parent that is a file fails first: {error:#}");
    assert!(!std::path::Path::new(&temp.child("file/inside/deeper")).exists(), "nothing below a file is made");
}

#[test]
fn the_sync_of_a_drive_is_counted_with_the_other_os_calls() {
    let host = DefaultXlStorageHost::new();

    global_sync(&host);

    let counted = host.os_metrics().report().life_time_ops.expect("a sync is an OS call like any other");
    assert_eq!(counted.get("Sync").copied(), Some(1), "the sync was counted once");
}

#[test]
fn reading_a_directory_walks_the_regular_file_and_the_directory_and_leaves_out_the_links_that_stand_for_a_directory_or_for_nothing() {
    let temp = UnitDir::new("readdir-links");
    let host = DefaultXlStorageHost::new();
    std::fs::write(temp.child("plain"), b"x").unwrap();
    std::fs::create_dir(temp.child("sub")).unwrap();
    std::os::unix::fs::symlink("sub", temp.child("to-dir")).unwrap();
    std::os::unix::fs::symlink("gone", temp.child("to-nothing")).unwrap();

    let mut walked = Vec::new();
    read_dir_fn(&host, &temp.path(), |name, _mode| { walked.push(name); Ok(()) }).unwrap();
    walked.sort();

    assert_eq!(walked, vec!["plain".to_string(), "sub".to_string()], "a link to a directory and a link to nothing at all are not walked, the file and the directory are");
}

#[test]
fn a_listing_of_an_entry_whose_target_names_a_name_the_file_system_cannot_hold_keeps_that_answer() {
    let temp = UnitDir::new("nametoolong-list");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("n".repeat(300), temp.child("bad")).unwrap();

    let error = list_entries(&host, &temp.path(), None).unwrap_err();

    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "the type of the entry cannot be taken and the listing does not dress that up: {error:#}");
}

#[test]
fn reading_a_directory_of_an_entry_whose_target_names_a_name_the_file_system_cannot_hold_keeps_that_answer() {
    let temp = UnitDir::new("nametoolong-walk");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("n".repeat(300), temp.child("bad")).unwrap();

    let error = read_dir_fn(&host, &temp.path(), |_name, _mode| Ok(())).unwrap_err();

    assert_eq!(carried_errno(&error), Some(libc::ENAMETOOLONG), "the walk stops at the entry whose type cannot be taken: {error:#}");
}

#[test]
fn a_listing_stops_at_the_number_of_entries_it_was_given() {
    let temp = UnitDir::new("limit");
    let host = DefaultXlStorageHost::new();
    for name in ["a", "b", "c"] {
        std::fs::write(temp.child(name), b"x").unwrap();
    }

    let entries = list_entries(&host, &temp.path(), Some(2)).unwrap();

    assert_eq!(entries.len(), 2, "the listing names two entries and stops: {entries:?}");
}

/// Walks `dir` with `read_dir_fn` through one closure: its n-th call (n counts from 1) answers `script(n)`. Returns what
/// the walk answered and the names it handed to the closure.
fn walk_scripted(host: &DefaultXlStorageHost, dir: &str, script: &dyn Fn(usize) -> crate::prelude::Result<()>) -> (crate::prelude::Result<()>, Vec<String>) {
    let mut seen = Vec::new();
    let outcome = read_dir_fn(host, dir, |name, _mode| {
        seen.push(name);
        script(seen.len())
    });
    (outcome, seen)
}

#[test]
fn a_walk_goes_on_after_a_failing_visit_and_stops_when_a_visit_is_done_for_now() {
    let temp = UnitDir::new("walk-script");
    let host = DefaultXlStorageHost::new();
    for name in ["a", "b", "c", "d"] {
        std::fs::write(temp.child(name), b"x").unwrap();
    }
    std::fs::create_dir(temp.child("sub")).unwrap();
    std::os::unix::fs::symlink("sub", temp.child("to-dir")).unwrap();
    let script = |call: usize| match call {
        1 => Err(anyhow!("this entry cannot be handled")),
        3 => Err(StorageError::DoneForNow.into()),
        _ => Ok(()),
    };

    let (outcome, seen) = walk_scripted(&host, &temp.path(), &script);
    assert!(outcome.is_ok(), "the failure of one visit does not fail the walk, and DoneForNow is not a failure: {outcome:?}");
    assert_eq!(seen.len(), 3, "the walk visited the entry whose visit failed and the one after it, and stopped at DoneForNow: {seen:?}");
    assert!(!seen.contains(&"to-dir".to_string()), "a link to a directory is not an entry of the walk: {seen:?}");

    // The same walk over a directory that is not there is empty, and over a name no file system can hold is refused.
    let (outcome, seen) = walk_scripted(&host, &temp.child("absent"), &script);
    assert!(outcome.is_ok(), "a directory that is not there has nothing to walk: {outcome:?}");
    assert!(seen.is_empty(), "so nothing is visited");
    let (outcome, seen) = walk_scripted(&host, &temp.child(&"x".repeat(300)), &script);
    assert_eq!(carried_errno(&outcome.unwrap_err()), Some(libc::ENAMETOOLONG), "any other answer of the file system is the answer of the walk");
    assert!(seen.is_empty(), "and nothing was visited");
}

#[test]
fn a_directory_whose_next_entry_cannot_be_read_is_a_failing_disk_for_a_walk_and_for_a_listing() {
    let temp = UnitDir::new("getdents-eio");
    let plan = FaultPlan::new();
    let host = FaultyHost::in_ci(&plan);
    std::fs::write(temp.child("plain"), b"x").unwrap();
    plan.fail(OsCall::ReadDirEntry, &temp.path(), libc::EIO);

    let mut visited = 0;
    let walked = read_dir_fn(&host, &temp.path(), |_name, _mode| { visited += 1; Ok(()) }).unwrap_err();
    let listed = list_entries(&host, &temp.path(), None).unwrap_err();

    assert!(s3lite_errkit::has(&walked, &StorageError::FaultyDisk), "the EIO of a directory read is a faulty disk for the walk: {walked:#}");
    assert!(s3lite_errkit::has(&listed, &StorageError::FaultyDisk), "and for the listing: {listed:#}");
    assert_eq!(visited, 0, "the entry that could not be read was not visited");

    plan.heal();
    assert_eq!(list_entries(&host, &temp.path(), None).unwrap(), vec!["plain".to_string()], "the same directory lists once the disk answers again");
}

#[test]
fn an_entry_whose_type_the_directory_cannot_tell_takes_the_type_of_what_it_stands_for() {
    let temp = UnitDir::new("entry-type-unknown");
    let plan = FaultPlan::new();
    let host = FaultyHost::in_ci(&plan);
    std::fs::write(temp.child("plain"), b"x").unwrap();
    std::fs::create_dir(temp.child("sub")).unwrap();
    // The file system does not say what an entry is, and asking for it fails: the entry is told by its own stat.
    plan.fail(OsCall::EntryType, &temp.path(), libc::EIO);

    let mut walked = Vec::new();
    read_dir_fn(&host, &temp.path(), |name, mode| { walked.push((name, mode.is_dir())); Ok(()) }).unwrap();
    walked.sort();

    assert_eq!(walked, vec![("plain".to_string(), false), ("sub".to_string(), true)], "the file is a file and the directory a directory, as their stat tells");
    let mut listed = list_entries(&host, &temp.path(), None).unwrap();
    listed.sort();
    assert_eq!(listed, vec!["plain".to_string(), "sub/".to_string()], "the listing names them the same way");
}
