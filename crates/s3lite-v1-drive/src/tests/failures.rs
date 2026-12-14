//! Every call of the file system and of the format ports fails in turn.

use super::fakes::{Fuse, SYSTEM, data_dir_name, marker, moved_version, object, version};
use super::support::{Rig, abandoned, at, faulty, formats, live, put_file, settings};
use crate::V1Drive;
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, Deletion, Location, NewVersion, ObjectDeletions, Removing, UploadCommit, Version, VersionId,
    WalkRequest,
};
use std::io::ErrorKind;

const KINDS: [ErrorKind; 5] = [
    ErrorKind::Other,
    ErrorKind::NotFound,
    ErrorKind::StorageFull,
    ErrorKind::DirectoryNotEmpty,
    ErrorKind::PermissionDenied,
];

/// Runs `act` on a fresh drive once for every call it makes, each time with that call failing, then looks at the drive.
fn sweep(setup: fn(&Rig), act: fn(&Rig), check: fn(&Rig)) {
    for kind in KINDS {
        for calls in 0.. {
            let rig = Rig::new();
            setup(&rig);
            *rig.files.kind.lock().unwrap() = kind;
            rig.fuse.arm(calls);
            act(&rig);
            let blew = rig.fuse.blew();
            rig.fuse.arm(-1);
            check(&rig);
            if !blew {
                break;
            }
        }
    }
}

fn nothing(_: &Rig) {}

fn removal(byte: u8) -> Deletion {
    Deletion::Remove {
        id: VersionId([byte; 16]),
        restore: None,
    }
}

fn two_versions(rig: &Rig) {
    rig.write("a/k", moved_version(1, 10));
    rig.write_inline("a/k", version(2, 20), Some(b"inline"));
    for byte in [101, 102, 9] {
        rig.put(&format!("bucket/a/k/{}/part.1", data_dir_name(byte)), b"12345");
    }
}

/// No version is left without its data.
fn readable(rig: &Rig) {
    if let Ok(read) = rig.drive.read_version(at("a/k"), Some(VersionId([1; 16])), false) {
        assert!(rig.exists(&format!("bucket/a/k/{}", data_dir_name(101))), "{read:?}");
    }
}

#[test]
fn opening() {
    for kind in KINDS {
        for calls in 0.. {
            let base = tempfile::tempdir().unwrap();
            let root = base.path().join("drive");
            put_file(&root.join(SYSTEM).join("format.json"), b"drive:a");
            put_file(&root.join(SYSTEM).join("tmp/x/y"), b"x");
            put_file(&root.join(SYSTEM).join("buckets/b/.metacache/y"), b"x");
            put_file(&root.join(".writable-check-1.tmp"), b"x");
            let fuse = Fuse::quiet();
            let files = faulty(&fuse);
            *files.kind.lock().unwrap() = kind;
            fuse.arm(calls);
            let _ = V1Drive::open_on(files, settings(root), formats(&fuse));
            if !fuse.blew() {
                break;
            }
        }
    }
}

#[test]
fn identity_and_volumes() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.drive_id();
        let _ = rig.drive.healing();
        let _ = rig.drive.make_volumes(&["other"]);
        let _ = rig.drive.list_volumes();
        let _ = rig.drive.stat_volume("other");
        let _ = rig.drive.delete_volume("other", true);
    };
    sweep(nothing, act, nothing);
}

#[test]
fn files() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.write_all(at("d/f"), b"x");
        let _ = rig.drive.append_file(at("d/f"), b"x");
        let _ = rig.drive.read_all(at("d/f"));
        let _ = rig.drive.read_at(at("d/f"), 0, &mut [0; 2]);
        let _ = rig.drive.read_stream(at("d/f"), 0, None);
        let _ = rig.drive.create_file(at("d/g"), Some(1), &mut &b"x"[..]);
        let _ = rig.drive.list_directory(at("d"), 0);
        let _ = rig.drive.stat_files(at("d/*"), true);
        let _ = rig.drive.stat_files(at("d/f"), false);
    };
    sweep(nothing, act, nothing);
}

#[test]
fn moves_and_removals() {
    let setup: fn(&Rig) = |rig| {
        for path in ["bucket/a/f", "bucket/b/f", "bucket/s/p", "bucket/c/d/f", "bucket/t/f"] {
            rig.put(path, b"x");
        }
        std::fs::create_dir_all(rig.path("bucket/empty")).unwrap();
    };
    let act: fn(&Rig) = |rig| {
        let tree = Removing {
            recursive: true,
            immediate: true,
        };
        let _ = rig.drive.rename_file(at("a/"), at("empty/"));
        let _ = rig.drive.rename_part(at("s/p"), at("u/part.1"), b"m");
        let _ = rig.drive.delete_path(at("b"), tree);
        let _ = rig.drive.delete_path(at("c/d/f"), Removing::default());
        let _ = rig.drive.delete_paths("bucket", &["t"]);
        let _ = rig.drive.purge_trash();
    };
    sweep(setup, act, nothing);
}

#[test]
fn writing_a_version() {
    let act: fn(&Rig) = |rig| {
        let write = NewVersion {
            version: version(0, 30),
            inline: Some(b"x".to_vec()),
            first: false,
        };
        let _ = rig.drive.write_version(at("a/k"), write.clone(), &live());
        let first = NewVersion {
            first: true,
            ..write
        };
        let _ = rig.drive.write_version(at("new"), first, &live());
        let _ = rig.drive.update_version(at("a/k"), version(2, 20), true, &live());
    };
    sweep(two_versions, act, readable);
}

#[test]
fn reading_a_version() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.read_version(at("a/k"), None, true);
        let _ = rig.drive.read_record(at("a/k"), false);
    };
    sweep(two_versions, act, readable);
}

#[test]
fn deleting_versions() {
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.delete_version(at("a/k"), removal(1), &live());
        let mark = Deletion::Mark {
            marker: marker(3, 30),
            create: false,
        };
        let _ = rig.drive.delete_version(at("a/k"), mark, &live());
        let objects = vec![ObjectDeletions {
            path: "a/k".to_string(),
            deletions: vec![removal(2), removal(3)],
        }];
        let _ = rig.drive.delete_versions("bucket", objects, &live());
    };
    sweep(two_versions, act, readable);
}

#[test]
fn deleting_the_last_version() {
    let setup: fn(&Rig) = |rig| rig.write("a/k", version(1, 10));
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.delete_version(at("a/k"), removal(1), &live());
    };
    sweep(setup, act, nothing);
}

#[test]
fn removing_what_is_unreferenced() {
    let setup: fn(&Rig) = |rig| {
        two_versions(rig);
        rig.write_inline("a/k", version(5, 5), Some(b"x"));
        let _ = rig.drive.delete_version(at("a/k"), removal(5), &abandoned());
    };
    let act: fn(&Rig) = |rig| {
        let _ = rig.drive.remove_unreferenced(at("a/k"), &live());
    };
    sweep(setup, act, readable);
}

fn staged_commit(rig: &Rig) {
    let mut next = object(0, 40, 10);
    next.data_dir = DataDirId([7; 16]);
    let volume = format!("{SYSTEM}/tmp");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("a/k"),
        version: Version::Object(Box::new(next)),
        inline: None,
    };
    let _ = rig.drive.commit_upload(request, &live());
}

/// After any single failure the object reads as it was or as it was to become.
fn old_or_new(rig: &Rig) {
    let latest = rig.drive.read_version(at("a/k"), None, false).unwrap();
    let modified = latest.version.modified_ns();
    assert!(modified == 10 || modified == 40);
    let directory = if modified == 10 { 100 } else { 7 };
    assert!(rig.exists(&format!("bucket/a/k/{}/part.1", data_dir_name(directory))));
}

#[test]
fn committing_an_upload() {
    let setup: fn(&Rig) = |rig| {
        rig.write("a/k", version(0, 10));
        rig.put(&format!("bucket/a/k/{}/part.1", data_dir_name(100)), b"old");
        rig.put(&format!("{SYSTEM}/tmp/u/{}/part.1", data_dir_name(7)), b"new");
    };
    sweep(setup, staged_commit, old_or_new);
}

#[test]
fn taking_a_commit_back() {
    let setup: fn(&Rig) = |rig| {
        rig.write("a/k", version(0, 10));
        rig.put(&format!("bucket/a/k/{}/xl.meta.bkp", data_dir_name(9)), b"XL0");
    };
    let act: fn(&Rig) = |rig| {
        let undo = Deletion::Remove {
            id: VersionId([0; 16]),
            restore: Some(DataDirId([9; 16])),
        };
        let _ = rig.drive.delete_version(at("a/k"), undo, &live());
    };
    sweep(setup, act, nothing);
}

#[test]
fn checking_parts() {
    let setup: fn(&Rig) = |rig| {
        rig.put(&format!("bucket/k/{}/part.1", data_dir_name(101)), b"123456789");
        rig.put("bucket/k/part.1.meta", b"x");
    };
    let act: fn(&Rig) = |rig| {
        let checked = object(1, 10, 10);
        let _ = rig.drive.check_parts(at("k"), &checked, None);
        let _ = rig.drive.verify_parts(at("k"), &checked, None);
        let _ = rig.drive.check_parts(at("k"), &checked, Some(b"x"));
        let _ = rig.drive.read_part_records("bucket", &["k/part.1.meta"]);
    };
    sweep(setup, act, nothing);
}

#[test]
fn walking() {
    let setup: fn(&Rig) = |rig| {
        for key in ["d__XLDIR__", "d/x", "o"] {
            rig.write(key, version(1, 10));
        }
    };
    let act: fn(&Rig) = |rig| {
        let request = WalkRequest {
            volume: "bucket".to_string(),
            base: "d/".to_string(),
            recursive: true,
            filter_prefix: String::new(),
            forward_to: String::new(),
            limit: 0,
            report_not_found: true,
        };
        let _ = rig.drive.walk(&request, &mut |_| Ok(()));
        let whole = WalkRequest {
            base: String::new(),
            ..request
        };
        let _ = rig.drive.walk(&whole, &mut |_| Ok(()));
    };
    sweep(setup, act, nothing);
}
