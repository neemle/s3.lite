//! The plain directory calls of the drive: what a listing names, what it leaves out, what it refuses, and how far a
//! mkdir-all walks before it gives up. The files are real - a symbolic link naming itself, a link whose target walks
//! into a file, a named pipe - because the type of an entry is exactly what these calls decide on.
use anyhow::anyhow;
use crate::cmd::os_unix::{global_sync, list_entries, os_mkdir_all};
use crate::prelude::Error;
use crate::host::DefaultXlStorageHost;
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
