//! The caches of the listings that a drive holds at start: every bucket's `.metacache` directory is moved to the trash
//! directory of the drive to be deleted there, a bucket without caches is left alone, and a bucket whose caches cannot be moved
//! does not stop the others (the walk of the buckets goes on past the failure of one move).
use super::*;
use crate::cmd::{AppState, RootXlStorageHost};
use crate::domain::kernel::sysdirs::SysDirs;
use std::path::{Path, PathBuf};

fn host() -> RootXlStorageHost {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    RootXlStorageHost::of(app)
}

/// An empty drive directory.
fn drive(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let directory = std::env::temp_dir().join(format!("s3lite-trash-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn files_below(directory: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            found.extend(files_below(&entry.path()));
        } else {
            found.push(entry.path());
        }
    }
    found
}

#[test]
fn the_caches_of_the_buckets_are_moved_to_the_trash_and_a_bucket_without_caches_is_left_alone() {
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    let root = drive("moved");
    let buckets = root.join(sys_dirs.buckets());
    std::fs::create_dir_all(buckets.join("with-caches").join(".metacache").join("id-1")).unwrap();
    std::fs::write(buckets.join("with-caches").join(".metacache").join("id-1").join("block-0.s2"), b"a block").unwrap();
    std::fs::create_dir_all(buckets.join("without-caches")).unwrap();
    std::fs::write(buckets.join("stray-file"), b"not a bucket").unwrap();

    rename_all_bucket_metacache(host(), root.to_str().unwrap(), &sys_dirs).expect("the caches are moved");

    assert!(!buckets.join("with-caches").join(".metacache").exists(), "the caches of the bucket are gone from the meta directory");
    assert!(buckets.join("without-caches").is_dir() && buckets.join("stray-file").is_file(), "what holds no caches stays");
    let trashed: Vec<PathBuf> = files_below(&root.join(sys_dirs.trash()));
    assert_eq!(trashed.len(), 1, "{trashed:?}");
    assert_eq!(std::fs::read(&trashed[0]).unwrap(), b"a block");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_drive_without_a_buckets_directory_has_no_caches_to_move() {
    let root = drive("empty");
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    rename_all_bucket_metacache(host(), root.to_str().unwrap(), &sys_dirs).expect("a drive that never listed anything has nothing to move");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_trash_directory_that_cannot_be_used_leaves_the_caches_where_they_are() {
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    let root = drive("blocked");
    let caches = root.join(sys_dirs.buckets()).join("bucket").join(".metacache");
    std::fs::create_dir_all(&caches).unwrap();
    // the trash directory is a file: nothing can be moved below it
    let trash = root.join(sys_dirs.trash());
    std::fs::create_dir_all(trash.parent().unwrap()).unwrap();
    std::fs::write(&trash, b"in the way").unwrap();

    // the failure of the move of one bucket is not the failure of the walk
    rename_all_bucket_metacache(host(), root.to_str().unwrap(), &sys_dirs).expect("the walk goes on");

    assert!(caches.is_dir(), "a cache that could not be moved is not lost");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_move_of_a_cache_that_cannot_be_renamed_reports_the_paths() {
    let sys_dirs = SysDirs::new(".s3lite.sys").unwrap();
    let root = drive("report");
    std::fs::create_dir_all(root.join(sys_dirs.buckets()).join("bucket").join(".metacache")).unwrap();
    let trash = root.join(sys_dirs.trash());
    std::fs::create_dir_all(trash.parent().unwrap()).unwrap();
    std::fs::write(&trash, b"in the way").unwrap();

    let failure = trash_bucket_metacache(&host(), root.to_str().unwrap(), &sys_dirs, "bucket").unwrap_err();

    assert!(failure.to_string().contains("unable to rename"), "{failure:#}");
    let _ = std::fs::remove_dir_all(&root);
}
