//! Local-drive integration checks for metadata, permissions, and path handling.
use crate::common::{BUCKET, bucket_drive, ctx, format_json, get_version, object_version, open_drive, open_formatted, rename_in};
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use s3lite_types::cmd::{CHECK_PART_UNKNOWN, FileInfo, StorageError, XlMetaV2, is_xl2_v1_format};
use s3lite_xl_storage::cmd::{new_xl_storage, read_dir_fn};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

fn is(error: &anyhow::Error, want: StorageError) -> bool {
    s3lite_errkit::has(error, &want)
}

fn carried_errno(error: &anyhow::Error) -> Option<i32> {
    s3lite_errkit::find::<_, std::io::Error>(error).and_then(std::io::Error::raw_os_error)
}

fn object_with_data_dir(version_id: &str, data_dir: &str, seconds: i64) -> FileInfo {
    let mut info = object_version("object", version_id, seconds);
    info.data_dir = data_dir.to_owned();
    info
}

#[tokio::test]
async fn a_directory_in_place_of_format_json_reports_a_corrupted_backend_until_repaired() {
    let drive = open_drive("format-read-directory");
    let path = drive.path(".s3lite.sys/format.json");
    fs::create_dir(&path).unwrap();

    let error = drive.api().get_disk_id().unwrap_err();

    assert!(is(&error, StorageError::CorruptedBackend), "{error:#}");
    fs::remove_dir(&path).unwrap();
    fs::write(&path, format_json("disk-a", &[&["disk-a", "disk-b"]], "SIPMOD+PARITY")).unwrap();
    assert_eq!(drive.api().get_disk_id().unwrap(), "disk-a");
}

#[tokio::test]
async fn rename_reads_the_destination_but_ignores_a_truncated_xl_meta() {
    let drive = bucket_drive("truncated-destination-meta").await;
    let object_dir = drive.path(&format!("{BUCKET}/object"));
    fs::create_dir(&object_dir).unwrap();
    let info = object_with_data_dir("", "22222222-2222-4222-8222-222222222222", 1_000);
    let mut existing = XlMetaV2::default();
    existing.add_version(info.clone()).unwrap();
    let encoded = existing.append_to(Vec::new()).unwrap();
    let truncated = &encoded[..9];
    assert!(is_xl2_v1_format(truncated));
    fs::write(object_dir.join("xl.meta"), truncated).unwrap();

    rename_in(&drive, "staged", "object", &info).await.unwrap();

    let stored = get_version(&drive, "object", "").await.unwrap();
    assert_eq!(stored.data_dir, info.data_dir);
    assert_eq!(stored.num_versions, 1);
}

#[tokio::test]
async fn legacy_destination_metadata_can_be_a_dangling_or_looping_symlink() {
    let format = format_json("disk-a", &[&["disk-a", "disk-b"]], "CRCMOD");
    let drive = open_formatted("legacy-destination-link", &format, 0, 0, 0).unwrap();
    drive.xl.make_vol(&ctx(), BUCKET).await.unwrap();
    let info = object_with_data_dir("", "22222222-2222-4222-8222-222222222222", 1_000);

    for (object, target) in [("missing-target", "removed-metadata"), ("loop", "xl.meta")] {
        let directory = drive.path(&format!("{BUCKET}/{object}"));
        fs::create_dir(&directory).unwrap();
        symlink(target, directory.join("xl.json")).unwrap();
        let result = rename_in(&drive, object, object, &info).await;
        assert!(fs::symlink_metadata(directory.join("xl.json")).is_err());
        if object == "loop" {
            assert_eq!(fs::read_link(directory.join("xl.meta")).unwrap(), std::path::Path::new(target));
            let error = result.unwrap_err();
            assert_eq!(carried_errno(&error), Some(libc::ELOOP), "{error:#}");
            let error = drive.api().read_file_stream(&ctx(), StoragePath::new(BUCKET, "loop/xl.meta"), 0, 4)
                .await.err().unwrap();
            assert_eq!(carried_errno(&error), Some(libc::ELOOP), "{error:#}");
        } else {
            result.unwrap();
            assert!(!fs::symlink_metadata(directory.join("xl.meta")).unwrap().is_symlink());
            assert_eq!(get_version(&drive, object, "").await.unwrap().data_dir, info.data_dir);
        }
    }
}

#[tokio::test]
async fn cleanup_refuses_truncated_metadata_and_keeps_the_objects_parts() {
    let drive = bucket_drive("truncated-cleanup-meta").await;
    let data_dir = "22222222-2222-4222-8222-222222222222";
    let dir = drive.path(&format!("{BUCKET}/object"));
    fs::create_dir_all(dir.join(data_dir)).unwrap();
    fs::write(dir.join(data_dir).join("part.1"), b"object data").unwrap();
    let mut metadata = XlMetaV2::default();
    metadata.add_version(object_with_data_dir("", data_dir, 1_000)).unwrap();
    let bytes = metadata.append_to(Vec::new()).unwrap();
    let truncated = &bytes[..9];
    assert!(is_xl2_v1_format(truncated));
    fs::write(dir.join("xl.meta"), truncated).unwrap();

    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "object".into()).await.unwrap_err();
    assert_eq!(fs::read(dir.join("xl.meta")).unwrap(), truncated);
    assert_eq!(fs::read(dir.join(data_dir).join("part.1")).unwrap(), b"object data");
}

#[tokio::test]
async fn cleanup_leaves_metadata_with_a_damaged_inline_key_unwritten() {
    const VERSION: &str = "11111111-1111-4111-8111-111111111111";
    let drive = bucket_drive("damaged-inline-key").await;
    let object = drive.path(&format!("{BUCKET}/object"));
    fs::create_dir(&object).unwrap();
    let mut info = object_with_data_dir(VERSION, "", 1_700_000_000);
    info.data = Some(b"object data".to_vec());
    info.set_inline_data();
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    let mut bytes = metadata.append_to(Vec::new()).unwrap();

    // The indexed xl.meta checksum excludes inline data. Flip a bit in the stored key.
    let inline_offset = bytes.len() - metadata.data.len();
    let key_offset = metadata.data.windows(VERSION.len()).position(|key| key == VERSION.as_bytes()).unwrap();
    bytes[inline_offset + key_offset] ^= 0x80;
    let path = object.join("xl.meta");
    fs::write(&path, &bytes).unwrap();
    let before = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    fs::OpenOptions::new().write(true).open(&path).unwrap()
        .set_times(fs::FileTimes::new().set_modified(before)).unwrap();

    drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), "object".into()).await.unwrap();

    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), before);
}

#[tokio::test]
async fn file_operations_reject_overlong_components_before_touching_existing_data() {
    let drive = bucket_drive("long-component").await;
    let object = drive.path(&format!("{BUCKET}/existing"));
    fs::write(&object, b"existing data").unwrap();
    let overlong = "x".repeat(256);
    let info = object_with_data_dir("", "22222222-2222-4222-8222-222222222222", 1_000);
    let movement = RenameMove {
        src: StoragePath::new(BUCKET, &overlong), dst: StoragePath::new(BUCKET, "existing"),
    };
    let error = drive.api().rename_data(&ctx(), movement, info.clone(), Default::default()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");

    let error = drive.api().check_parts(&ctx(), BUCKET.into(), overlong.clone(), info).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    let error = drive.api().delete_bulk(&ctx(), BUCKET.into(), vec![overlong.clone()]).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    let error = drive.xl.write_all(&ctx(), BUCKET, &overlong, b"new data".to_vec()).await.unwrap_err();
    assert!(is(&error, StorageError::FileNameTooLong), "{error:#}");
    assert_eq!(fs::read(object).unwrap(), b"existing data");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn unavailable_directory_permissions_surface_at_storage_entry_points() {
    const CHILD: &str = "S3LITE_XL_IT_PERMISSIONS";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "on_disk::unavailable_directory_permissions_surface_at_storage_entry_points", "--nocapture"])
            .env(CHILD, "1")
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }

    struct RestoreUser(libc::uid_t);
    impl Drop for RestoreUser {
        fn drop(&mut self) {
            let _ = unsafe { libc::seteuid(self.0) };
        }
    }

    let format = format_json("disk-a", &[&["disk-a", "disk-b"]], "CRCMOD");
    let drive = open_formatted("permission-denied", &format, 0, 0, 0).unwrap();
    drive.xl.make_vol(&ctx(), BUCKET).await.unwrap();
    let locked = drive.path("locked");
    let public = drive.path(&format!("{BUCKET}/listing"));
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("file"), b"stored data").unwrap();
    fs::create_dir(&public).unwrap();
    let stage = drive.path(&format!("{BUCKET}/stage"));
    let destination = drive.path(&format!("{BUCKET}/destination"));
    fs::create_dir(&stage).unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(stage.join("xl.meta"), b"staged metadata").unwrap();
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o555)).unwrap();
    let live_dir = "22222222-2222-4222-8222-222222222222";
    let orphan_dir = "33333333-3333-4333-8333-333333333333";
    let info = object_with_data_dir("", live_dir, 1_000);
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info.clone()).unwrap();
    let bytes = metadata.append_to(Vec::new()).unwrap();
    let unlistable = drive.path(&format!("{BUCKET}/unlistable"));
    fs::create_dir(&unlistable).unwrap();
    fs::write(unlistable.join("xl.meta"), &bytes).unwrap();
    fs::set_permissions(&unlistable, fs::Permissions::from_mode(0o111)).unwrap();
    let uncleanable = drive.path(&format!("{BUCKET}/uncleanable"));
    fs::create_dir_all(uncleanable.join(orphan_dir)).unwrap();
    fs::create_dir_all(uncleanable.join(live_dir)).unwrap();
    let unreadable_part = uncleanable.join(live_dir).join("part.1");
    fs::write(&unreadable_part, b"existing part").unwrap();
    fs::set_permissions(&unreadable_part, fs::Permissions::from_mode(0o000)).unwrap();
    fs::write(uncleanable.join("xl.meta"), &bytes).unwrap();
    fs::set_permissions(&uncleanable, fs::Permissions::from_mode(0o555)).unwrap();
    let legacy_unlistable = drive.path(&format!("{BUCKET}/legacy-unlistable"));
    fs::create_dir(&legacy_unlistable).unwrap();
    fs::set_permissions(&legacy_unlistable, fs::Permissions::from_mode(0o111)).unwrap();
    let legacy_readonly = drive.path(&format!("{BUCKET}/legacy-readonly"));
    fs::create_dir(&legacy_readonly).unwrap();
    fs::write(legacy_readonly.join("part.1"), b"legacy part").unwrap();
    fs::write(legacy_readonly.join("xl.json"), b"legacy metadata").unwrap();
    fs::set_permissions(&legacy_readonly, fs::Permissions::from_mode(0o555)).unwrap();
    symlink(locked.join("file"), public.join("unreadable-link")).unwrap();
    symlink(locked.join("volume"), drive.path("locked-volume")).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    fs::set_permissions(&drive.dir, fs::Permissions::from_mode(0o555)).unwrap();
    fs::set_permissions(drive.path(BUCKET), fs::Permissions::from_mode(0o555)).unwrap();

    {
        let owner = unsafe { libc::geteuid() };
        let _restore = RestoreUser(owner);
        if owner == 0 {
            // These files must be readable with O_NOATIME after dropping privileges.
            for object in [&unlistable, &uncleanable] {
                std::os::unix::fs::chown(object.join("xl.meta"), Some(65_534), None).unwrap();
            }
            assert_eq!(unsafe { libc::seteuid(65_534) }, 0, "the child test must exercise filesystem permissions");
        }

        let error = read_dir_fn(&*drive.xl.host, public.to_str().unwrap(), |_, _| Ok(())).unwrap_err();
        assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
        let inaccessible = crate::common::endpoint(&locked.join("file"), 0, 0, 0);
        let error = new_xl_storage(inaccessible, false, drive.xl.host.clone(), drive.xl.sys.clone())
            .err().unwrap();
        assert_eq!(carried_errno(&error), Some(libc::EACCES), "{error:#}");
        let error = drive.xl.make_vol(&ctx(), "cannot-create").await.unwrap_err();
        assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
        let error = drive.xl.make_vol(&ctx(), "locked-volume").await.unwrap_err();
        assert!(is(&error, StorageError::DiskAccessDenied), "{error:#}");
        let movement = RenameMove {
            src: StoragePath::new(BUCKET, "stage"),
            dst: StoragePath::new(BUCKET, "destination"),
        };
        let mut inline = info.clone();
        inline.data_dir.clear();
        inline.data = Some(b"staged metadata".to_vec());
        inline.set_inline_data();
        let error = drive.api().rename_data(&ctx(), movement, inline, Default::default()).await.unwrap_err();
        assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");

        for object in ["unlistable", "uncleanable"] {
            assert_eq!(drive.xl.read_all(&ctx(), BUCKET, &format!("{object}/xl.meta")).await.unwrap(), bytes);
            let error = drive.api().clean_abandoned_data(&ctx(), BUCKET.into(), object.into()).await.unwrap_err();
            assert!(is(&error, StorageError::FileAccessDenied), "{object}: {error:#}");
        }
        let verified = drive.api().verify_file(&ctx(), BUCKET.into(), "uncleanable".into(), info.clone()).await.unwrap();
        assert_eq!(verified.results, [CHECK_PART_UNKNOWN]);
        let move_to = |object| RenameMove {
            src: StoragePath::new(BUCKET, "stage"), dst: StoragePath::new(BUCKET, object),
        };
        let error = drive.api().rename_data(&ctx(), move_to("legacy-unlistable"), info.clone(), Default::default())
            .await.unwrap_err();
        assert!(is(&error, StorageError::FileAccessDenied), "{error:#}");
        let error = drive.api().rename_data(&ctx(), move_to("legacy-readonly"), info, Default::default())
            .await.unwrap_err();
        assert_eq!(carried_errno(&error), Some(libc::EACCES), "{error:#}");
    }

    fs::set_permissions(&drive.dir, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(drive.path(BUCKET), fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&unlistable, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&uncleanable, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&unreadable_part, fs::Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(&legacy_unlistable, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&legacy_readonly, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fs::read(locked.join("file")).unwrap(), b"stored data");
    assert_eq!(fs::read(stage.join("xl.meta")).unwrap(), b"staged metadata");
    assert!(!destination.join("xl.meta").exists());
    assert!(!drive.path("cannot-create").exists());
    assert_eq!(fs::read(uncleanable.join("xl.meta")).unwrap(), bytes);
    assert!(uncleanable.join(orphan_dir).is_dir());
    assert_eq!(fs::read(unreadable_part).unwrap(), b"existing part");
    assert_eq!(fs::read(legacy_readonly.join("part.1")).unwrap(), b"legacy part");
    assert_eq!(fs::read(legacy_readonly.join("xl.json")).unwrap(), b"legacy metadata");
    assert!(!legacy_readonly.join("xl.meta").exists());
}
