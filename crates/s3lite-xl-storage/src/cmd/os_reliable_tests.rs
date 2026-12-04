//! The reliable wrappers around the OS calls of the drive: how often a write or a rename is retried when the
//! directories of its path disappear, what is refused before the file system is asked at all, and which answer of
//! the file system is kept exactly as it is. The paths are real - a symbolic link that leads nowhere, a link that
//! walks into itself, a name no file system can hold, a destination on a second file system.
use crate::cmd::os_reliable::{make_all_directories, open_file_all, reliable_mkdir_all, rename_all, retry_when_not_empty};
use crate::host::DefaultXlStorageHost;
use crate::prelude::Error;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::RequestError;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

/// The directory of this test, removed again when the test ends.
struct UnitDir {
    dir: PathBuf,
}

impl UnitDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("s3lite-xl-reliable-{tag}-{}", std::process::id()));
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
fn a_directory_below_a_link_that_leads_nowhere_is_tried_again_from_a_higher_base_and_still_refused() {
    let temp = UnitDir::new("mkdir-enoent");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("nowhere", temp.child("link")).unwrap();

    let error = make_all_directories(&host, &temp.child("link/inside"), FileMode(0o755), &temp.path()).unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied), "a directory below a link that leads nowhere cannot be reached, and that is said plainly: {error:#}");
    assert!(!std::path::Path::new(&temp.child("link/inside")).exists(), "the second attempt, made from the parent of the base, made nothing either");
}

#[test]
fn the_retry_of_a_mkdir_all_stays_at_its_own_base_when_the_base_names_no_directory_above() {
    let temp = UnitDir::new("mkdir-base");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("nowhere", temp.child("link")).unwrap();

    let error = reliable_mkdir_all(&host, &temp.child("link/inside"), FileMode(0o755), "").unwrap_err();

    assert_eq!(carried_errno(&error), Some(libc::ENOENT), "there is no higher base to retry from, so the retry answers the same way: {error:#}");
    assert!(!s3lite_errkit::has(&error, &StorageError::FileAccessDenied), "the retry itself does not dress the answer up: {error:#}");
}

#[test]
fn a_directory_the_file_system_cannot_walk_into_is_not_reported_as_a_missing_one() {
    let temp = UnitDir::new("mkdir-loop");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("loop", temp.child("loop")).unwrap();

    let error = make_all_directories(&host, &temp.child("loop/inside"), FileMode(0o755), "").unwrap_err();

    assert_eq!(carried_errno(&error), Some(libc::ELOOP), "a link that walks into itself is neither a missing directory nor a refused one: {error:#}");
    assert!(!s3lite_errkit::has(&error, &StorageError::FileNotFound), "the drive does not claim the directory is simply not there: {error:#}");
}

#[test]
fn a_write_whose_directories_keep_disappearing_is_retried_once_per_level_and_then_refused() {
    let temp = UnitDir::new("open-enoent");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("nowhere", temp.child("link")).unwrap();

    let file = temp.child("link/inside/object/xl.meta");
    let error = open_file_all(&host, &file, libc::O_CREAT | libc::O_WRONLY, false, &temp.path()).unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied), "the path of the write leads through a link that leads nowhere: {error:#}");
    assert!(!std::path::Path::new(&file).exists(), "no level of the path was ever made, so the file was never opened");
}

#[test]
fn a_rename_whose_destination_directories_keep_disappearing_is_retried_while_the_source_is_still_there() {
    let temp = UnitDir::new("rename-enoent");
    let host = DefaultXlStorageHost::new();
    std::os::unix::fs::symlink("nowhere", temp.child("link")).unwrap();
    let source = temp.child("source");
    std::fs::write(&source, b"payload").unwrap();

    let destination = temp.child("link/inside/object/xl.meta");
    let error = rename_all(&host, &source, &destination, &temp.path()).unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::FileAccessDenied), "the destination of the rename cannot be reached: {error:#}");
    assert_eq!(std::fs::read(&source).unwrap(), b"payload", "the source of every attempt was still in place, so each attempt was retried rather than given up");
    assert!(!std::path::Path::new(&destination).exists(), "nothing was moved to the unreachable destination");
}

#[test]
fn a_rename_across_two_file_systems_is_refused_and_names_both_of_its_paths() {
    let temp = UnitDir::new("xdev");
    let host = DefaultXlStorageHost::new();
    let other = PathBuf::from("/dev/shm").join(format!("s3lite-xl-reliable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&other);
    std::fs::create_dir_all(&other).unwrap();
    assert_ne!(
        std::fs::metadata(temp.path()).unwrap().dev(),
        std::fs::metadata(&other).unwrap().dev(),
        "the second directory must sit on another file system for a rename to cross devices",
    );

    let source = temp.child("source");
    std::fs::write(&source, b"payload").unwrap();
    let destination = other.join("destination").to_str().unwrap().to_string();

    let error = rename_all(&host, &source, &destination, "").unwrap_err();
    let text = error.to_string();
    assert!(text.contains(&StorageError::CrossDeviceLink.to_string()), "a rename that cannot cross the two file systems is refused as such: {text}");
    assert!(text.contains(&format!("({source})->({destination})")), "the refusal names both paths it could not join: {text}");
    assert_eq!(std::fs::read(&source).unwrap(), b"payload", "the payload stayed on its own file system");

    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn a_rename_that_names_no_destination_or_names_too_much_moves_nothing() {
    let temp = UnitDir::new("rename-guards");
    let host = DefaultXlStorageHost::new();
    let source = temp.child("source");
    std::fs::write(&source, b"payload").unwrap();

    let error = rename_all(&host, &source, "", &temp.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a rename without a destination renames nothing: {error:#}");

    let too_long = "x".repeat(256);
    let error = rename_all(&host, &temp.child(&too_long), &temp.child("destination"), &temp.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNameTooLong), "a source name no file system can hold is refused before the file system is asked: {error:#}");

    let error = rename_all(&host, &source, &temp.child(&too_long), &temp.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNameTooLong), "a destination name no file system can hold is refused before the file system is asked: {error:#}");

    assert_eq!(std::fs::read(&source).unwrap(), b"payload", "the payload is still where it was");
    assert!(!std::path::Path::new(&temp.child("destination")).exists(), "no destination was made");
}

#[test]
fn a_name_no_file_system_can_hold_is_refused_before_any_directory_is_made() {
    let temp = UnitDir::new("long-names");
    let host = DefaultXlStorageHost::new();
    let too_long = "y".repeat(256);

    let error = make_all_directories(&host, &temp.child(&too_long), FileMode(0o755), &temp.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNameTooLong), "a directory name no file system can hold is refused before the drive is asked: {error:#}");
    assert!(!std::path::Path::new(&temp.child(&too_long)).exists(), "nothing was made for the name that was refused");

    let error = open_file_all(&host, &temp.child(&format!("{too_long}/xl.meta")), libc::O_CREAT | libc::O_WRONLY, false, &temp.path()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNameTooLong), "the parent of the file is measured before any directory of it is made: {error:#}");
    assert!(!std::path::Path::new(&temp.child(&too_long)).exists(), "the parent of the refused file was never made either");
}

/// Runs `retry_when_not_empty` through one closure whose n-th call answers the errno `answers[n]` (0 is success, and so
/// is any call past the list). Returns what the retry answered and how often the closure was called.
fn retry_scripted(answers: &[i32]) -> (crate::prelude::Result<()>, usize) {
    let mut calls = 0;
    let outcome = retry_when_not_empty(|| {
        calls += 1;
        match answers.get(calls - 1) {
            Some(&errno) if errno != 0 => Err(std::io::Error::from_raw_os_error(errno).into()),
            _ => Ok(()),
        }
    });
    (outcome, calls)
}

#[test]
fn a_removal_that_finds_children_created_meanwhile_is_run_once_more_and_never_a_third_time() {
    let (outcome, calls) = retry_scripted(&[libc::ENOTEMPTY]);
    assert!(outcome.is_ok(), "the second run, with nothing created meanwhile, removes the directory");
    assert_eq!(calls, 2, "a directory that was not empty is tried exactly once more");

    let (outcome, calls) = retry_scripted(&[libc::ENOTEMPTY, libc::ENOTEMPTY, 0]);
    assert_eq!(carried_errno(&outcome.unwrap_err()), Some(libc::ENOTEMPTY), "the answer of the second run is the answer");
    assert_eq!(calls, 2, "the retry happens once");

    let (outcome, calls) = retry_scripted(&[]);
    assert!(outcome.is_ok());
    assert_eq!(calls, 1, "a removal that worked is not repeated");

    let (outcome, calls) = retry_scripted(&[libc::EACCES]);
    assert_eq!(carried_errno(&outcome.unwrap_err()), Some(libc::EACCES), "a refusal passes through unchanged");
    assert_eq!(calls, 1, "only a directory that was not empty is retried");
}
