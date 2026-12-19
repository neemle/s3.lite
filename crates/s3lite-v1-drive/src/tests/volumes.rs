use super::fakes::SYSTEM;
use super::support::Rig;
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::DriveError;

#[test]
fn a_volume_is_made_examined_listed_and_deleted() {
    let rig = Rig::new();
    let drive = &rig.drive;
    assert_eq!(drive.make_volume("bucket"), Err(DriveError::VolumeExists));
    drive.make_volumes(&["bucket", "other"]).unwrap();
    rig.put("file", b"x");
    std::fs::create_dir(rig.path("ab")).unwrap();
    let mut names = drive.list_volumes().unwrap();
    names.sort();
    assert_eq!(names, [SYSTEM, "bucket", "other"]);
    let info = drive.stat_volume("other").unwrap();
    assert_eq!(info.name, "other");
    assert!(info.created.is_some());
    drive.delete_volume("other", false).unwrap();
    assert_eq!(drive.stat_volume("other"), Err(DriveError::VolumeNotFound));
}

#[test]
fn bad_volume_names_are_refused() {
    let rig = Rig::new();
    for name in ["", "ab", ".", "..", "bucket/..", "bucket//x", "bu\0cket"] {
        assert_eq!(rig.drive.make_volume(name), Err(DriveError::InvalidArgument));
        assert_eq!(rig.drive.stat_volume(name), Err(DriveError::VolumeNotFound));
        assert_eq!(rig.drive.delete_volume(name, true), Err(DriveError::VolumeNotFound));
    }
    assert_eq!(rig.drive.make_volumes(&["ab"]), Err(DriveError::InvalidArgument));
}

#[test]
fn a_volume_with_content_is_deleted_only_by_force() {
    let rig = Rig::new();
    rig.put("bucket/key/xl.meta", b"x");
    assert_eq!(rig.drive.delete_volume("bucket", false), Err(DriveError::VolumeNotEmpty));
    rig.drive.delete_volume("bucket", true).unwrap();
    assert!(!rig.exists("bucket"));
    assert_eq!(rig.entries(&format!("{SYSTEM}/tmp/.trash")), 0);
    assert_eq!(rig.drive.delete_volume("bucket", true), Err(DriveError::VolumeNotFound));
}

#[test]
fn a_failed_removal_of_a_volume_is_reported() {
    let rig = Rig::new();
    rig.fuse.arm(1);
    let answer = rig.drive.delete_volume("bucket", false);
    assert!(matches!(answer, Err(DriveError::Unexpected(_))));
}
