//! The OS layer on files that are not what the drive expects: sockets and links in a directory, links that lead
//! nowhere, a rename across file systems, and the retries when a directory is not what it seems.
use crate::common::{BUCKET, bucket_drive, ctx, env, is_storage_err};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::cmd::StorageError as SE;
use s3lite_xl_storage::cmd::{
    access, is_dir_empty, make_all_directories, read_dir, read_dir_fn, read_dir_n,
    remove_directory_tree, rename_all,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

struct Dir(PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("s3lite-xl-oslayer-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }
    fn path_string(&self, rel: &str) -> String {
        self.0.join(rel).to_str().unwrap().to_string()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_listing_names_files_and_directories_and_leaves_links_to_directories_and_gone_targets_out() {
    let dir = Dir::new("links");
    std::fs::create_dir_all(dir.0.join("realdir")).unwrap();
    std::fs::write(dir.0.join("file"), b"x").unwrap();
    symlink(dir.0.join("file"), dir.0.join("link-to-file")).unwrap();
    symlink(dir.0.join("realdir"), dir.0.join("link-to-dir")).unwrap();
    symlink(dir.0.join("nowhere"), dir.0.join("dangling")).unwrap();
    symlink(dir.0.join("loop-b"), dir.0.join("loop-a")).unwrap();
    symlink(dir.0.join("loop-a"), dir.0.join("loop-b")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(dir.0.join("socket")).unwrap();

    let mut entries = read_dir(env(), &dir.path_string("")).unwrap();
    entries.sort();
    assert_eq!(entries, ["", "file", "link-to-file", "realdir/"], "a socket is listed with an empty name");
}

#[test]
fn a_link_whose_target_cannot_be_looked_at_fails_the_listing_with_that_error() {
    let dir = Dir::new("longlink");
    symlink("n".repeat(300), dir.0.join("long-target")).unwrap();
    let error = read_dir(env(), &dir.path_string("")).unwrap_err();
    assert!(error.to_string().to_lowercase().contains("too long"), "{error:#}");
}

#[test]
fn a_listing_with_a_limit_of_nothing_is_empty_and_a_file_is_no_directory_to_list() {
    let dir = Dir::new("limits");
    std::fs::write(dir.0.join("file"), b"x").unwrap();
    assert!(read_dir_n(env(), &dir.path_string(""), 0).unwrap().is_empty());
    let error = read_dir(env(), &dir.path_string("file")).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNotFound), "{error:#}");
    read_dir_fn(env(), &dir.path_string("file"), |_, _| panic!("a file has no entries")).expect("nothing to visit");
    assert!(!is_dir_empty(env(), &dir.path_string("file"), false), "a file is no empty directory");
}

#[test]
fn access_names_the_missing_path_and_refuses_a_name_that_is_no_path() {
    let dir = Dir::new("access");
    let error = access(&dir.path_string("missing")).unwrap_err();
    assert!(error.to_string().contains("lstat"), "{error:#}");
    assert!(access("bad\0name").is_err());
    access(&dir.path_string("")).unwrap();
}

#[test]
fn a_directory_below_a_link_that_leads_nowhere_cannot_be_made_or_renamed_into() {
    let dir = Dir::new("danglingparent");
    symlink(dir.0.join("nowhere"), dir.0.join("link")).unwrap();
    let base = dir.path_string("");
    let error = make_all_directories(env(), &dir.path_string("link/sub"), FileMode(0o777), &base).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");

    std::fs::write(dir.0.join("source"), b"x").unwrap();
    let error = rename_all(env(), &dir.path_string("source"), &dir.path_string("link/sub/target"), &base).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    assert!(dir.0.join("source").exists(), "the source stays where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_below_a_link_that_leads_nowhere_fails_after_the_retries() {
    let drive = bucket_drive("danglingwrite").await;
    symlink(drive.path("nowhere"), drive.path("bucket-a/link")).unwrap();
    let error = drive.api().write_all(&ctx(), BUCKET.into(), "link/file".into(), b"x".to_vec()).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("no such file"), "{error:#}");
}

#[test]
fn renaming_below_a_file_or_onto_a_directory_with_content_is_refused() {
    let dir = Dir::new("renamebad");
    std::fs::write(dir.0.join("file"), b"x").unwrap();
    std::fs::create_dir_all(dir.0.join("full")).unwrap();
    std::fs::write(dir.0.join("full/inside"), b"x").unwrap();
    let base = dir.path_string("");
    let error = rename_all(env(), &dir.path_string("file/below"), &dir.path_string("other"), &base).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    let error = rename_all(env(), &dir.path_string("file"), &dir.path_string("full"), &base).unwrap_err();
    assert!(!is_storage_err(&error, &SE::FileNotFound), "a rename onto a directory is not a missing file: {error:#}");
    assert!(dir.0.join("file").exists());
}

#[test]
fn a_rename_to_another_file_system_names_both_paths() {
    let shared_memory = std::path::Path::new("/dev/shm");
    let dir = Dir::new("exdev");
    use std::os::unix::fs::MetadataExt;
    if !shared_memory.is_dir() || std::fs::metadata(shared_memory).unwrap().dev() == std::fs::metadata(&dir.0).unwrap().dev() {
        return; // one file system for everything: there is no other one to rename to
    }
    std::fs::write(dir.0.join("source"), b"x").unwrap();
    let target = shared_memory.join(format!("s3lite-xl-exdev-{}", std::process::id()));
    std::fs::create_dir_all(&target).unwrap();
    let result = rename_all(env(), &dir.path_string("source"), target.join("file").to_str().unwrap(), target.to_str().unwrap());
    let _ = std::fs::remove_dir_all(&target);
    let error = result.unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains(&SE::CrossDeviceLink.to_string()) && text.contains("source"), "{text}");
}

#[test]
fn removing_a_tree_below_a_file_is_refused_and_a_long_name_is_too_long() {
    let dir = Dir::new("removebad");
    std::fs::write(dir.0.join("file"), b"x").unwrap();
    let error = remove_directory_tree(env(), &dir.path_string("file/below")).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileAccessDenied), "{error:#}");
    let error = remove_directory_tree(env(), &dir.path_string(&"n".repeat(300))).unwrap_err();
    assert!(is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}
