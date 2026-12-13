//! What a replacement of an xl.meta answers when it cannot be made, or cannot be made durable.
use super::*;

/// While this value lives, the file system treats the calling thread as the unprivileged user `nobody`. The
/// file-system uid is a property of one thread on Linux, so no other test is affected.
struct AsNobody(libc::c_int);

impl AsNobody {
    fn enter() -> Self {
        // setfsuid answers with the uid it replaced, whether or not it took effect, so the second call tells the truth.
        let previous = unsafe { libc::setfsuid(65534) };
        assert_eq!(unsafe { libc::setfsuid(65534) }, 65534, "the thread has to become an unprivileged user");
        Self(previous)
    }
}

impl Drop for AsNobody {
    fn drop(&mut self) {
        unsafe { libc::setfsuid(self.0 as libc::uid_t) };
    }
}

fn set_mode(path: &str, mode: u32) {
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
}

#[tokio::test]
async fn the_metadata_of_a_volume_with_an_invalid_name_is_not_replaced() {
    let (drive, _dir) = open_drive("replace-bad-volume", FORMAT);

    let error = drive.replace_xl_meta(&Ctx::background(), "..", "obj", b"new").await.unwrap_err();

    assert!(is(&error, StorageError::VolumeNotFound), "{error:#}");
}

#[tokio::test]
async fn a_replacement_in_a_directory_that_cannot_be_opened_for_the_flush_is_reported() {
    let (drive, dir) = open_drive("replace-unreadable-dir", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), b"old").unwrap();
    // The user may put names into both directories of the replacement, but may not open that of the object.
    set_mode(&dir.child(".s3lite.sys/tmp"), 0o777);
    set_mode(&dir.child("photos/obj"), 0o733);

    let outcome = {
        let _nobody = AsNobody::enter();
        drive.replace_xl_meta(&ctx, "photos", "obj", b"new").await
    };
    set_mode(&dir.child("photos/obj"), 0o755);

    let error = outcome.unwrap_err();
    assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), b"new", "the failure is the flush after the rename");
}
