use super::fakes::{data_dir_name, marker, moved_version, version};
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{Deletion, DriveError, Version, VersionId, WalkEntry, WalkKind, WalkRequest};

fn request(base: &str) -> WalkRequest {
    WalkRequest {
        volume: "bucket".to_string(),
        base: base.to_string(),
        recursive: true,
        filter_prefix: String::new(),
        forward_to: String::new(),
        limit: 0,
        report_not_found: false,
    }
}

fn walk(rig: &Rig, request: &WalkRequest) -> Result<Vec<String>, DriveError> {
    let mut names = Vec::new();
    rig.drive.walk(request, &mut |entry| {
        names.push(entry.name);
        Ok(())
    })?;
    Ok(names)
}

fn names(rig: &Rig, request: &WalkRequest) -> Vec<String> {
    walk(rig, request).unwrap()
}

fn tree() -> Rig {
    let rig = Rig::new();
    for key in ["a", "a-b", "d/x", "d/y", "e__XLDIR__", "z"] {
        rig.write(key, version(1, 10));
    }
    rig.write("a/under", version(1, 10));
    rig
}

#[test]
fn entries_ascend_by_their_reported_names() {
    let rig = tree();
    let expected = ["a", "a-b", "d/", "d/x", "d/y", "e/", "z"];
    assert_eq!(names(&rig, &request("")), expected);
}

#[test]
fn an_object_is_not_descended_into_and_a_flat_walk_stops_at_prefixes() {
    let rig = tree();
    let flat = WalkRequest {
        recursive: false,
        ..request("")
    };
    assert_eq!(names(&rig, &flat), ["a", "a-b", "d/", "e/", "z"]);
}

#[test]
fn a_folder_object_and_the_prefix_of_its_name_are_both_reported() {
    let rig = Rig::new();
    rig.write("f__XLDIR__", version(1, 10));
    rig.write("f/in", version(1, 10));
    let mut kinds = Vec::new();
    let collect = &mut |entry: WalkEntry| {
        kinds.push((entry.name, entry.kind, entry.record.is_empty()));
        Ok(())
    };
    rig.drive.walk(&request(""), collect).unwrap();
    let expected = [
        ("f/".to_string(), WalkKind::FolderObject, false),
        ("f/".to_string(), WalkKind::Prefix, true),
        ("f/in".to_string(), WalkKind::Object, false),
    ];
    assert_eq!(kinds, expected);
}

#[test]
fn a_base_is_walked_with_its_folder_object_first() {
    let rig = tree();
    rig.write("d__XLDIR__", version(1, 10));
    assert_eq!(names(&rig, &request("d/")), ["d/", "d/x", "d/y"]);
    assert_eq!(names(&rig, &request("d")), ["d/x", "d/y"]);
    assert_eq!(names(&rig, &request("z")), ["z"]);
    assert_eq!(names(&rig, &request("/")).len(), 8);
}

#[test]
fn a_missing_base_is_silent_unless_it_is_to_be_reported() {
    let rig = tree();
    assert!(names(&rig, &request("none")).is_empty());
    let loud = WalkRequest {
        report_not_found: true,
        ..request("none")
    };
    assert_eq!(walk(&rig, &loud), Err(DriveError::FileNotFound));
    let elsewhere = WalkRequest {
        volume: "nowhere".to_string(),
        ..request("")
    };
    assert_eq!(walk(&rig, &elsewhere), Err(DriveError::VolumeNotFound));
    assert_eq!(walk(&rig, &request("..")), Err(DriveError::FileAccessDenied));
}

#[test]
fn a_prefix_filter_and_a_start_marker_narrow_the_walk() {
    let rig = tree();
    let filtered = WalkRequest {
        filter_prefix: "d".to_string(),
        ..request("")
    };
    assert_eq!(names(&rig, &filtered), ["d/", "d/x", "d/y"]);
    let forward = WalkRequest {
        forward_to: "d/y".to_string(),
        ..request("")
    };
    assert_eq!(names(&rig, &forward), ["d/", "d/y", "e/", "z"]);
}

#[test]
fn a_limit_counts_objects_with_a_visible_version() {
    let rig = Rig::new();
    rig.write("a", moved_version(1, 10));
    let gone = Deletion::Remove {
        id: VersionId([1; 16]),
        restore: None,
        free_version: Some(VersionId([77; 16])),
    };
    rig.drive.delete_version(at("a"), gone, &live()).unwrap();
    for key in ["b", "c"] {
        rig.write(key, Version::DeleteMarker(marker(1, 10)));
    }
    rig.write("d", version(1, 10));
    rig.write("e", version(1, 10));
    let limited = WalkRequest {
        limit: 1,
        ..request("")
    };
    assert_eq!(names(&rig, &limited), ["a", "b", "c", "d"]);
}

#[test]
fn a_tree_that_cannot_hold_a_key_is_no_prefix() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.path("bucket/empty/deeper")).unwrap();
    rig.put(&format!("bucket/left/{}/part.1", data_dir_name(1)), b"x");
    rig.put("bucket/old/legacy/part.1", b"x");
    rig.put("bucket/stray/part.1", b"x");
    rig.put("bucket/oldest/xl.json", b"x");
    rig.put("bucket/plain", b"x");
    assert_eq!(names(&rig, &request("")), ["stray/"]);
}

#[test]
fn a_record_that_is_empty_or_garbage_is_listed_as_found() {
    let rig = Rig::new();
    rig.put("bucket/blank/xl.meta", b"");
    rig.put("bucket/broken/xl.meta", b"garbage");
    assert_eq!(names(&rig, &request("")), ["broken"]);
}

#[test]
fn a_walk_that_meets_a_failure_fails_and_is_never_shorter() {
    let full = names(&tree(), &request(""));
    for calls in 0.. {
        let rig = tree();
        rig.fuse.arm(calls);
        let answer = walk(&rig, &request(""));
        let blew = rig.fuse.blew();
        assert!(answer.is_err() || answer == Ok(full.clone()), "{calls}: {answer:?}");
        if !blew {
            break;
        }
    }
}

#[test]
fn a_key_named_like_a_record_is_listed_and_does_not_abort_the_walk() {
    let rig = Rig::new();
    rig.write("p/xl.meta", version(1, 10));
    rig.write("q", version(1, 10));
    assert_eq!(names(&rig, &request("")), ["p/", "p/xl.meta", "q"]);
}

#[test]
fn a_marker_before_a_prefix_but_after_its_bare_name_keeps_the_prefix() {
    let rig = Rig::new();
    for key in ["a/under", "a!", "b"] {
        rig.write(key, version(1, 10));
    }
    let forward = WalkRequest {
        forward_to: "a!".to_string(),
        ..request("")
    };
    assert_eq!(names(&rig, &forward), ["a!", "a/", "a/under", "b"]);
}

#[test]
fn the_caller_ends_a_walk_by_its_answer() {
    let rig = tree();
    let answer = rig.drive.walk(&request(""), &mut |_| Err(DriveError::Canceled));
    assert_eq!(answer, Err(DriveError::Canceled));
}
