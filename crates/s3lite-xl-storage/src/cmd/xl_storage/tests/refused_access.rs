//! What the drive answers when the file system refuses the access of the user it runs as. The drive of a server is
//! usually owned by the user of the server, so a directory or a file that the user may not touch is a state an
//! operator can really leave behind (a wrong owner, a mode taken away). The tests make the file system see the thread
//! as the unprivileged user `nobody`: the file-system uid is a property of one thread on Linux, so no other test is
//! affected, and every call below runs on the thread of the test.
use super::*;

/// While this value lives, the file system treats the calling thread as an unprivileged user.
struct Unprivileged {
    previous: libc::c_int,
}

impl Unprivileged {
    const NOBODY: libc::uid_t = 65534;

    fn enter() -> Self {
        // setfsuid answers with the uid it replaced, whether or not it took effect, so the second call tells the truth.
        let previous = unsafe { libc::setfsuid(Self::NOBODY) };
        let current = unsafe { libc::setfsuid(Self::NOBODY) };
        assert!(previous != 0 || current == Self::NOBODY as libc::c_int, "a thread of root has to become an unprivileged user for the file system");
        Self { previous }
    }
}

impl Drop for Unprivileged {
    fn drop(&mut self) {
        unsafe { libc::setfsuid(self.previous as libc::uid_t) };
    }
}

fn set_mode(path: &str, mode: u32) {
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
}

#[test]
fn an_empty_directory_object_that_the_file_system_will_not_let_go_of_is_a_refused_destination() {
    let (drive, dir) = open_drive("refused-rmdir", FORMAT);
    std::fs::create_dir_all(dir.child("photos/locked/to")).unwrap();
    set_mode(&dir.child("photos/locked"), 0o555);

    let outcome = {
        let _nobody = Unprivileged::enter();
        drive.clear_empty_dir_destination(&dir.child("photos/locked/to"))
    };
    set_mode(&dir.child("photos/locked"), 0o755);

    let error = err_of(outcome);
    assert!(is(&error, StorageError::FileAccessDenied), "the refusal of the file system is told as a refused access: {error:#}");
    assert!(holds(&dir, "photos/locked/to"), "the empty directory that could not be removed is still there");
}

#[tokio::test]
async fn a_legacy_metadata_that_the_file_system_will_not_rename_keeps_the_refusal_of_the_file_system() {
    let (drive, dir) = open_drive("refused-legacy-rename", LEGACY_FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.json"), br#"{"version":"1.0.1"}"#).unwrap();
    let movement = rename_within("photos", ".tmp/one", "obj");
    let state = drive.plan_rename(&movement, &inline_upload("photos", ".tmp/one", VERSION_A, b"hello")).unwrap();
    set_mode(&dir.child("photos/obj"), 0o555);

    let outcome = {
        let _nobody = Unprivileged::enter();
        drive.read_dst_meta(&state, true)
    };
    set_mode(&dir.child("photos/obj"), 0o755);

    let error = err_of(outcome);
    assert_eq!(carried_errno(&error), Some(libc::EACCES), "an xl.json that cannot be renamed is not a missing object, the answer of the file system is kept: {error:#}");
    assert!(holds(&dir, "photos/obj/xl.json"), "the legacy metadata is where it was");
    assert!(!holds(&dir, "photos/obj/xl.meta"), "and no metadata was made");
}

#[tokio::test]
async fn a_part_the_file_system_will_not_let_the_drive_read_is_refused_and_counted_unknown() {
    let (storage, dir) = open_drive("refused-bitrot", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj/data")).unwrap();
    let part = dir.child("photos/obj/data/part.1");
    std::fs::write(&part, b"abcdefghij").unwrap();
    set_mode(&part, 0o000);

    let mut hasher = s3lite_types::reloc::erasure::SHA256.new();
    hasher.write_from(b"abcdefghij").unwrap();
    let mut info = new_file_info("obj", 4, 2);
    info.erasure.checksums = vec![s3lite_types::cmd::ChecksumInfo { part_number: 1, algorithm: s3lite_types::reloc::erasure::SHA256, hash: hasher.sum(&[]) }];
    let object_part = ObjectPartInfo { number: 1, size: 10, actual_size: 10, mod_time: Default::default(), ..Default::default() };

    let (verified, result) = {
        let _nobody = Unprivileged::enter();
        let spec = BitrotSpec { part_size: 10, algo: s3lite_types::reloc::erasure::SHA256, sum: &info.erasure.checksums[0].hash, shard_size: 0 };
        let verified = storage.bitrot_verify(&ctx, &part, spec).await;
        (verified, storage.verify_part(&ctx, &part, &info, &object_part).await)
    };
    set_mode(&part, 0o644);

    let error = err_of(verified);
    assert!(is(&error, StorageError::FileAccessDenied), "a part the user may not read is a refused access: {error:#}");
    assert_eq!(result, s3lite_types::cmd::CHECK_PART_UNKNOWN, "the check cannot tell a good part from a bad one, so it answers unknown");
}

#[tokio::test]
async fn a_part_is_reported_absent_only_by_a_drive_that_holds_the_volume() {
    let (storage, dir) = open_drive("read-parts-absent", FORMAT);
    let ctx = Ctx::background();
    storage.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/upload/data")).unwrap();
    let absent = s3lite_types::cmd::ObjectPartInfo::FILE_ABSENT;
    let meta = |upload: &str| vec![format!("{upload}/data/part.1.meta")];

    let parts = storage.read_parts(&ctx, "photos", meta("upload")).await.unwrap();
    assert_eq!(parts[0].as_ref().unwrap().error, absent, "the volume is there and the part is not");

    let parts = storage.read_parts(&ctx, "movies", meta("upload")).await.unwrap();
    let error = &parts[0].as_ref().unwrap().error;
    assert!(!error.is_empty() && error != absent, "a drive without the volume cannot tell: {error}");

    // A name the file system cannot hold fails for another reason than a missing file.
    let parts = storage.read_parts(&ctx, "photos", meta(&"q".repeat(256))).await.unwrap();
    let error = &parts[0].as_ref().unwrap().error;
    assert!(!error.is_empty() && error != absent, "an unreadable path is not an absent part: {error}");
}
