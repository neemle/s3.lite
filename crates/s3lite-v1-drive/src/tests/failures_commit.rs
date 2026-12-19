//! The sweeps of the commit, the part checks and the walk.

use super::failures::{nothing, sweep};
use super::fakes::{SYSTEM, data_dir_name, marker, moved_version, object, version};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{
    DataDirId, DataDirectory, Deletion, Location, ObjectDeletions, UploadCommit, Version, VersionId, WalkRequest,
};

fn staged_commit(rig: &Rig) {
    let mut next = object(0, 40, 10);
    next.data_dir = DataDirId([7; 16]);
    let volume = format!("{SYSTEM}/tmp");
    let request = UploadCommit {
        staged: Location::new(&volume, "u"),
        object: at("a/k"),
        version: Version::Object(Box::new(next)),
        inline: None,
        healing: false,
        free_version: Some(VersionId([77; 16])),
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
            restore: Some(DataDirectory::Id(DataDirId([9; 16]))),
            free_version: None,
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
            rig.write_inline(key, version(1, 10), Some(b"inline"));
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

#[test]
fn committing_a_new_object() {
    let setup: fn(&Rig) = |rig| {
        rig.put(&format!("{SYSTEM}/tmp/u/{}/part.1", data_dir_name(7)), b"new");
    };
    sweep(setup, staged_commit, nothing);
}

#[test]
fn healing_and_overwriting_a_moved_version() {
    let setup: fn(&Rig) = |rig| {
        for key in ["a/k", "m", "n"] {
            rig.write(key, moved_version(0, 10));
        }
        rig.put("bucket/a/k/legacy/part.1", b"old");
        let dd = data_dir_name(100);
        rig.put(&format!("bucket/a/k/{dd}/part.1"), b"damaged");
        rig.put(&format!("{SYSTEM}/tmp/u/{dd}/part.1"), b"new");
    };
    let act: fn(&Rig) = |rig| {
        let volume = format!("{SYSTEM}/tmp");
        let request = UploadCommit {
            staged: Location::new(&volume, "u"),
            object: at("a/k"),
            version: version(0, 20),
            inline: None,
            healing: true,
            free_version: None,
        };
        let _ = rig.drive.commit_upload(request, &live());
        let over = || Deletion::Mark {
            marker: marker(0, 30),
            create: false,
            free_version: Some(VersionId([77; 16])),
        };
        let _ = rig.drive.delete_version(at("m"), over(), &live());
        let request = ObjectDeletions {
            path: "n".to_string(),
            deletions: vec![over()],
        };
        let _ = rig.drive.delete_versions("bucket", vec![request], &live());
    };
    sweep(setup, act, |_| {});
}
