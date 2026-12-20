use super::fakes::SYSTEM;
use super::support::{Rig, at};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{DriveError, Location, Removing};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;

const ONE: Removing = Removing {
    recursive: false,
    immediate: false,
};
const TREE: Removing = Removing {
    recursive: true,
    immediate: false,
};

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[test]
fn whole_files_are_written_appended_and_read() {
    let rig = Rig::new();
    let drive = &rig.drive;
    drive.write_all(at("a/b"), b"hello").unwrap();
    drive.write_all(at("a/b"), b"hi").unwrap();
    drive.append_file(at("a/b"), b" there").unwrap();
    assert_eq!(drive.read_all(at("a/b")).unwrap(), b"hi there");
    assert_eq!(drive.read_all(at("a")), Err(DriveError::FileNotFound));
    assert_eq!(drive.read_all(at("none")), Err(DriveError::FileNotFound));
}

#[test]
fn paths_that_climb_or_are_too_long_are_refused() {
    let rig = Rig::new();
    let long = "x".repeat(256);
    for path in ["", ".", "..", "a/../b", "/a", "a//b", "a\0"] {
        assert_eq!(rig.drive.read_all(at(path)), Err(DriveError::FileAccessDenied));
    }
    assert_eq!(rig.drive.read_all(at(&long)), Err(DriveError::NameTooLong));
    let elsewhere = Location::new("nowhere", "a");
    assert_eq!(rig.drive.read_all(elsewhere), Err(DriveError::VolumeNotFound));
}

#[test]
fn a_directory_lists_names_without_links_to_directories() {
    let rig = Rig::new();
    rig.put("bucket/d/file", b"x");
    rig.put("bucket/d/sub/file", b"x");
    std::os::unix::fs::symlink(rig.path("bucket/d/sub"), rig.path("bucket/d/link")).unwrap();
    std::os::unix::fs::symlink(rig.path("bucket/d/file"), rig.path("bucket/d/pointer")).unwrap();
    let odd = std::ffi::OsStr::from_bytes(b"\xff");
    std::fs::write(rig.path("bucket/d").join(odd), b"x").unwrap();
    let names = rig.drive.list_directory(at("d"), 0).unwrap();
    assert_eq!(sorted(names), ["file", "pointer", "sub/"]);
    assert_eq!(rig.drive.list_directory(at("d"), 1).unwrap().len(), 1);
    assert_eq!(rig.drive.list_directory(at(""), 0).unwrap(), ["d/"]);
    assert_eq!(rig.drive.list_directory(at("e"), 0), Err(DriveError::FileNotFound));
}

#[test]
fn a_file_is_created_once_with_the_announced_size() {
    let rig = Rig::new();
    let drive = &rig.drive;
    drive.create_file(at("f"), Some(3), &mut &b"abc"[..]).unwrap();
    assert!(drive.create_file(at("f"), Some(3), &mut &b"abc"[..]).is_err());
    drive.create_file(at("any"), None, &mut &b"abcd"[..]).unwrap();
    let less = drive.create_file(at("less"), Some(4), &mut &b"ab"[..]);
    assert_eq!(less, Err(DriveError::LessData));
    let more = drive.create_file(at("more"), Some(1), &mut &b"ab"[..]);
    assert_eq!(more, Err(DriveError::MoreData));
    assert!(rig.exists("bucket/more"));
}

#[test]
fn a_short_staged_file_takes_its_directory_with_it() {
    let rig = Rig::new();
    let staging = format!("{SYSTEM}/tmp");
    let staged = Location::new(&staging, "u/dd/part.1");
    let answer = rig.drive.create_file(staged, Some(4), &mut &b"ab"[..]);
    assert_eq!(answer, Err(DriveError::LessData));
    assert!(!rig.exists(&format!("{staging}/u/dd")));
}

#[test]
fn reads_at_an_offset_and_as_a_stream() {
    let rig = Rig::new();
    rig.put("bucket/f", b"0123456789");
    let mut buffer = [0; 4];
    assert_eq!(rig.drive.read_at(at("f"), 2, &mut buffer), Ok(4));
    assert_eq!(&buffer, b"2345");
    assert_eq!(rig.drive.read_at(at("f"), 8, &mut buffer), Ok(2));
    let mut text = String::new();
    let mut stream = rig.drive.read_stream(at("f"), 3, Some(4)).unwrap();
    stream.read_to_string(&mut text).unwrap();
    assert_eq!(text, "3456");
    text.clear();
    let mut rest = rig.drive.read_stream(at("f"), 7, None).unwrap();
    rest.read_to_string(&mut text).unwrap();
    assert_eq!(text, "789");
}

#[test]
fn a_read_past_the_end_or_of_no_file_fails() {
    let rig = Rig::new();
    rig.put("bucket/d/f", b"0123456789");
    for (offset, length) in [(8, 3), (u64::MAX, 2)] {
        let answer = rig.drive.read_stream(at("d/f"), offset, Some(length));
        assert_eq!(answer.err(), Some(DriveError::FileCorrupt));
    }
    assert_eq!(rig.drive.read_at(at("d"), 0, &mut [0]), Err(DriveError::FileNotFound));
}

#[test]
fn a_rename_moves_and_removes_the_emptied_parent() {
    let rig = Rig::new();
    rig.put("bucket/a/b/f", b"x");
    rig.drive.rename_file(at("a/b/f"), at("c/f")).unwrap();
    assert!(rig.exists("bucket/c/f"));
    assert!(!rig.exists("bucket/a"));
    assert!(rig.exists("bucket"));
    let mixed = rig.drive.rename_file(at("c/"), at("d"));
    assert_eq!(mixed, Err(DriveError::FileAccessDenied));
    std::fs::create_dir(rig.path("bucket/empty")).unwrap();
    rig.drive.rename_file(at("c/"), at("empty/")).unwrap();
    assert!(rig.exists("bucket/empty/f"));
}

#[test]
fn a_directory_does_not_replace_one_with_content() {
    let rig = Rig::new();
    rig.put("bucket/from/f", b"x");
    rig.put("bucket/to/f", b"x");
    let answer = rig.drive.rename_file(at("from/"), at("to/"));
    assert_eq!(answer, Err(DriveError::FileAccessDenied));
    rig.drive.rename_file(at("from/"), at("fresh/")).unwrap();
}

#[test]
fn a_part_is_renamed_with_its_record_beside_it() {
    let rig = Rig::new();
    rig.put("bucket/stage/s", b"data");
    rig.drive.rename_part(at("stage/s"), at("up/d/part.1"), b"record").unwrap();
    assert_eq!(std::fs::read(rig.path("bucket/up/d/part.1.meta")).unwrap(), b"record");
    assert!(!rig.exists("bucket/stage"));
    let gone = rig.drive.rename_part(at("stage/s"), at("up/d/part.1"), b"record");
    assert_eq!(gone, Err(DriveError::UploadNotFound));
}

#[test]
fn deleting_one_path_keeps_full_directories() {
    let rig = Rig::new();
    rig.put("bucket/a/b/f", b"x");
    rig.drive.delete_path(at("a"), ONE).unwrap();
    assert!(rig.exists("bucket/a/b/f"));
    assert_eq!(rig.drive.delete_path(at("a/"), ONE), Err(DriveError::FileNotFound));
    rig.drive.delete_path(at("a/b/f"), ONE).unwrap();
    assert!(!rig.exists("bucket/a"));
    assert!(rig.exists("bucket"));
    rig.drive.delete_path(at("a/b/f"), ONE).unwrap();
    std::fs::create_dir(rig.path("bucket/e")).unwrap();
    rig.drive.delete_path(at("e/"), ONE).unwrap();
    assert!(!rig.exists("bucket/e"));
}

#[test]
fn deleting_a_tree_moves_it_to_the_trash() {
    let rig = Rig::new();
    let trash = format!("{SYSTEM}/tmp/.trash");
    rig.put("bucket/a/b/f", b"x");
    rig.drive.delete_path(at("a/b"), TREE).unwrap();
    assert!(!rig.exists("bucket/a"));
    assert_eq!(rig.entries(&trash), 1);
    rig.put("bucket/c/f", b"x");
    let now = Removing {
        immediate: true,
        ..TREE
    };
    rig.drive.delete_path(at("c"), now).unwrap();
    assert_eq!(rig.entries(&trash), 1);
    rig.put(&format!("{trash}/file"), b"x");
    rig.drive.purge_trash().unwrap();
    assert_eq!(rig.entries(&trash), 0);
}

#[test]
fn several_paths_are_deleted_without_their_parents() {
    let rig = Rig::new();
    rig.put("bucket/a/f", b"x");
    rig.put("bucket/b", b"x");
    rig.drive.delete_paths("bucket", &["a/f", "b", "none"]).unwrap();
    assert!(rig.exists("bucket/a"));
    let bad = rig.drive.delete_paths("bucket", &["..", "a"]);
    assert_eq!(bad, Err(DriveError::FileAccessDenied));
    assert!(rig.exists("bucket/a"));
}

#[test]
fn a_full_drive_removes_in_place() {
    let mut met = false;
    for calls in 0..20_isize {
        let rig = Rig::new();
        *rig.files.kind.lock().unwrap() = std::io::ErrorKind::StorageFull;
        rig.put("bucket/a/f", b"x");
        rig.forget_log();
        rig.fuse.arm(calls);
        let answer = rig.drive.delete_path(at("a"), TREE);
        // the call that is refused for want of room is the move to the trash: the tree is removed in place instead
        if rig.fuse.blew() && rig.logged().get(usize::try_from(calls).unwrap()).is_some_and(|call| call.starts_with("rename ")) {
            answer.unwrap();
            assert!(!rig.exists("bucket/a"));
            assert_eq!(rig.entries(&format!("{SYSTEM}/tmp/.trash")), 0);
            met = true;
        }
    }
    assert!(met);
}

fn names(rig: &Rig, pattern: &str) -> Vec<String> {
    let found = rig.drive.stat_files(at(pattern), true).unwrap();
    sorted(found.into_iter().map(|file| file.name).collect())
}

#[test]
fn files_are_found_by_patterns() {
    let rig = Rig::new();
    rig.put("bucket/u/d/part.1", b"xx");
    rig.put("bucket/u/d/part.2", b"x");
    rig.put("bucket/u/d/other", b"x");
    assert_eq!(names(&rig, "u/d/part.*"), ["u/d/part.1", "u/d/part.2"]);
    assert_eq!(names(&rig, "u/?/part.[2-9]"), ["u/d/part.2"]);
    assert_eq!(names(&rig, "u/d/part.[^2]"), ["u/d/part.1"]);
    assert_eq!(names(&rig, "u/d/part.[x1]"), ["u/d/part.1"]);
    assert_eq!(names(&rig, "**/other"), ["u/d/other"]);
    let none = rig.drive.stat_files(at("u/d/part.[^]"), true);
    assert_eq!(none, Err(DriveError::PathNotFound));
    let open = rig.drive.stat_files(at("u/d/part.[1"), true);
    assert_eq!(open, Err(DriveError::PathNotFound));
}

#[test]
fn a_file_is_described() {
    let rig = Rig::new();
    rig.put("bucket/u/f", b"xx");
    let found = rig.drive.stat_files(at("u/f"), false).unwrap();
    assert_eq!((found[0].size, found[0].directory), (2, false));
    assert!(found[0].modified.is_some());
    assert_ne!(found[0].mode, 0);
    let none = rig.drive.stat_files(at("u/g"), false);
    assert_eq!(none, Err(DriveError::PathNotFound));
}

#[test]
fn a_link_check_that_fails_for_another_reason_than_a_missing_path_is_an_error() {
    use crate::files::Files;
    assert!(crate::local::LocalFiles.is_link(std::path::Path::new("a\0b")).is_err());
}

#[test]
fn a_double_star_at_the_end_brings_in_the_whole_tree_with_its_files() {
    let rig = Rig::new();
    rig.put("bucket/d/a", b"x");
    rig.put("bucket/d/sub/x", b"x");
    rig.put("bucket/e/f", b"x");
    assert_eq!(names(&rig, "d/**"), ["d", "d/a", "d/sub", "d/sub/x"]);
    // in the middle it only finds what the rest of the pattern names
    assert_eq!(names(&rig, "d/**/x"), ["d/sub/x"]);
}
