//! Which directories of a drive are empty, and which hold nothing but the data a delete left behind.
use s3lite_xl_storage::cmd::{holds_only_left_over_data, is_dir_empty};
use s3lite_xl_storage::host::DefaultXlStorageHost;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const DATA_DIR: &str = "11111111-1111-4111-8111-111111111111";

/// A temporary directory with the given files below it, removed on drop.
struct Tree(PathBuf);

impl Tree {
    fn with(tag: &str, files: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("s3lite-xl-left-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for file in files {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        Self(root)
    }

    fn at(&self, relative: &str) -> String {
        Path::new(&self.0).join(relative).to_str().unwrap().to_string()
    }

    fn only_left_overs(&self, relative: &str, seen: &mut HashSet<String>) -> bool {
        holds_only_left_over_data(&DefaultXlStorageHost::new(), &self.at(relative), seen)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_directory_is_empty_only_without_any_entry() {
    let tree = Tree::with("empty", &["full/file"]);
    std::fs::create_dir(tree.at("bare")).unwrap();
    let host = DefaultXlStorageHost::new();
    for legacy in [false, true] {
        assert!(is_dir_empty(&host, &tree.at("bare"), legacy), "legacy {legacy}");
        assert!(!is_dir_empty(&host, &tree.at("missing"), legacy), "legacy {legacy}");
    }
    assert!(!is_dir_empty(&host, &tree.at("full"), true));
    assert!(!is_dir_empty(&host, &tree.at(""), false), "it holds two directories");
}

#[test]
fn parts_of_a_data_directory_without_metadata_are_left_overs() {
    let part = format!("key/{DATA_DIR}/part.1");
    let tree = Tree::with("parts", &[&part, "key/other-data/part.1"]);
    let mut seen = HashSet::new();
    assert!(tree.only_left_overs(&format!("key/{DATA_DIR}"), &mut seen));
    assert!(!tree.only_left_overs("key/other-data", &mut seen), "not the name of a data directory");
    assert!(!tree.only_left_overs("missing", &mut seen), "what cannot be read stays listed");
    std::fs::create_dir(tree.at("nothing")).unwrap();
    assert!(tree.only_left_overs("nothing", &mut seen));
}

#[test]
fn a_key_anywhere_below_keeps_the_directories_above_it() {
    let tree = Tree::with("keys", &["current/a/b/xl.meta", "old/a/xl.json", "stray/a/readme"]);
    let mut seen = HashSet::new();
    assert!(!tree.only_left_overs("current", &mut seen));
    assert!(seen.contains(&tree.at("current/a")), "the way to the key is remembered: {seen:?}");
    assert!(!tree.only_left_overs("current/a", &mut seen), "answered from what was remembered");
    assert!(!seen.contains(&tree.at("current/a")));
    assert!(!tree.only_left_overs("old", &mut seen));
    assert!(!tree.only_left_overs("stray", &mut seen));
}

#[test]
fn every_entry_is_looked_at_not_only_the_first() {
    let part = format!("key/{DATA_DIR}/part.1");
    let tree = Tree::with("several", &[&part, "key/second/xl.meta", "key/third/xl.meta"]);
    assert!(!tree.only_left_overs("key", &mut HashSet::new()));
}

#[test]
fn parts_and_metadata_backups_of_any_data_directory_are_left_overs_of_their_key() {
    let other = "22222222-2222-4222-8222-222222222222";
    let files = [format!("key/{DATA_DIR}/part.1"), format!("key/{other}/xl.meta.bkp"), "key/legacy/part.1".to_string()];
    let names: Vec<&str> = files.iter().map(String::as_str).collect();
    let tree = Tree::with("several-data", &names);
    let mut seen = HashSet::new();
    assert!(tree.only_left_overs(&format!("key/{other}"), &mut seen), "a backup of the metadata is left over data");
    assert!(tree.only_left_overs("key/legacy", &mut seen), "the data directory of the old format has a fixed name");
    assert!(tree.only_left_overs("key", &mut seen), "no entry of the key holds anything else");
    assert!(seen.is_empty(), "nothing on the way to a key: {seen:?}");
}

#[test]
fn a_directory_with_the_name_of_metadata_keeps_the_directory_above_it() {
    let tree = Tree::with("named", &["current/xl.meta/entry", "old/xl.json/entry"]);
    for key in ["current", "old"] {
        assert!(!tree.only_left_overs(key, &mut HashSet::new()), "{key}: it may be metadata that cannot be read");
    }
}
