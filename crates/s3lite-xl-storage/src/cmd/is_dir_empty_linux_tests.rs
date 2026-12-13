//! Which directories hold nothing but what an interrupted delete leaves behind, and are therefore kept out of a
//! listing: only the parts and the metadata backup inside a data directory that no xl.meta names. Anything else, and
//! anything that cannot be read, keeps the directory listed.
use crate::cmd::OsMetrics;
use crate::cmd::is_dir_empty_linux::holds_only_left_over_data;
use crate::host::{DefaultXlStorageHost, OsCall, TraceBus, XlStorageHost};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const DATA_DIR: &str = "33333333-3333-4333-8333-333333333333";

/// The directory of this test, removed again when the test ends.
struct Tree {
    dir: PathBuf,
}

impl Tree {
    /// A directory holding the files `files`; a name that ends in a slash is made as an empty directory.
    fn new(tag: &str, files: &[&str]) -> Self {
        let dir = std::env::temp_dir().join(format!("s3lite-xl-leftover-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for file in files {
            let path = dir.join(file);
            if file.ends_with('/') {
                std::fs::create_dir_all(path).unwrap();
            } else {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, b"x").unwrap();
            }
        }
        Self { dir }
    }

    fn child(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Whether the directory `name` of the tree is one of left over data only, asked with nothing remembered.
fn left_over(tree: &Tree, name: &str) -> bool {
    holds_only_left_over_data(&DefaultXlStorageHost::default(), &tree.child(name), &mut HashSet::new())
}

#[test]
fn a_directory_without_any_file_is_left_over_and_one_that_cannot_be_read_is_not() {
    let tree = Tree::new("no-file", &["empty/", "nested/inner/"]);

    assert!(left_over(&tree, "empty"));
    assert!(left_over(&tree, "nested"));
    assert!(!left_over(&tree, "absent"), "a directory that cannot be read stays listed");
}

#[test]
fn the_parts_and_the_metadata_backup_of_a_data_directory_are_left_over() {
    let parts = [format!("obj/{DATA_DIR}/part.1"), format!("obj/{DATA_DIR}/part.2")];
    let backup = format!("kept/{DATA_DIR}/xl.meta.bkp");
    let tree = Tree::new("data", &[&parts[0], &parts[1], &backup, "old/legacy/part.1"]);

    assert!(left_over(&tree, "obj"), "parts that no metadata names");
    assert!(left_over(&tree, "kept"), "the backup of the metadata that a delete left in the data directory");
    assert!(left_over(&tree, "old"), "the data directory of an object of the legacy format");
}

#[test]
fn a_file_that_is_not_data_of_a_data_directory_keeps_the_directory_listed() {
    let other = format!("other/{DATA_DIR}/notes");
    let tree = Tree::new("other", &[&other, "plain/part.1"]);

    assert!(!left_over(&tree, "other"), "not a name of data");
    assert!(!left_over(&tree, "plain"), "a part outside a data directory is an object of its own");
}

#[test]
fn whatever_has_the_name_of_metadata_keeps_the_directory_listed() {
    let tree = Tree::new("metadata", &["file/xl.meta", "current/xl.meta/", "legacy/xl.json/"]);

    assert!(!left_over(&tree, "file"));
    assert!(!left_over(&tree, "current"), "a directory in the place of xl.meta");
    assert!(!left_over(&tree, "legacy"), "a directory in the place of xl.json");
}

#[test]
fn a_directory_found_to_hold_a_key_on_the_way_down_is_answered_from_memory_once() {
    let tree = Tree::new("seen", &["top/middle/obj/xl.meta"]);
    let host = DefaultXlStorageHost::default();
    let mut seen = HashSet::new();

    assert!(!holds_only_left_over_data(&host, &tree.child("top"), &mut seen));
    assert_eq!(seen, HashSet::from([tree.child("top/middle"), tree.child("top/middle/obj")]));

    // With the key gone from the drive, only the memory can still say that the directory holds one.
    std::fs::remove_file(tree.child("top/middle/obj/xl.meta")).unwrap();
    assert!(!holds_only_left_over_data(&host, &tree.child("top/middle"), &mut seen));
    assert!(holds_only_left_over_data(&host, &tree.child("top/middle"), &mut seen), "the answer was remembered for one question");
}

/// A host of a drive that answers EIO from the second directory entry it reads.
#[derive(Default)]
struct FailsSecondEntry {
    host: DefaultXlStorageHost,
    read: AtomicUsize,
}

impl XlStorageHost for FailsSecondEntry {
    fn trace(&self) -> TraceBus {
        self.host.trace()
    }
    fn os_metrics(&self) -> &OsMetrics {
        self.host.os_metrics()
    }
    fn os_fault(&self, call: OsCall, _path: &str) -> Option<std::io::Error> {
        let second = call == OsCall::ReadDirEntry && self.read.fetch_add(1, Ordering::SeqCst) > 0;
        second.then(|| std::io::Error::from_raw_os_error(libc::EIO))
    }
}

#[test]
fn a_directory_that_fails_when_it_is_read_whole_stays_listed() {
    // One entry: the look at the first name takes one read, the read of the whole directory is the second.
    let tree = Tree::new("fails-whole", &["obj/inner/"]);
    let host = FailsSecondEntry::default();

    assert!(!holds_only_left_over_data(&host, &tree.child("obj"), &mut HashSet::new()));
}
