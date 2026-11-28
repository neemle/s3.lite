use super::memory_drive_tests::MemoryDrive;
use super::upload_lifecycle_tests::erasure_set;
use super::super::*;
use s3lite_time::Timestamp;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

struct TempDriveDirectory(PathBuf);

impl TempDriveDirectory {
    fn create() -> Self {
        let directory = std::env::temp_dir().join(format!("s3lite-multipart-cleanup-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }
}

impl Drop for TempDriveDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cleanup_moves_expired_uploads_and_temp_dirs_without_touching_retained_uploads() {
    let root = TempDriveDirectory::create();
    let (mut set, _) = erasure_set();
    let old = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let now = Timestamp::now();
    let native_id = |id: &str, time: Timestamp| format!("{id}x{}", time.timestamp_nanos_opt().unwrap());
    let expired = native_id("2693bd1a-bc8f-4034-8cf7-afeadca64812", old);
    let current = native_id("cdf4b48b-23dc-42b3-a26f-93e1b55a9c8d", now);
    let multipart = root.0.join(set.sys().multipart());
    let temporary = root.0.join(set.sys().tmp());
    let trash = root.0.join(set.sys().trash());
    create_directories([
        multipart.join("empty-after-cleanup").join(&expired),
        multipart.join("retained").join(&current),
        multipart.join("retained/legacy-upload"),
        multipart.join("retained/vanished-metadata"),
        temporary.join("expired-write"),
        temporary.join("active-write"),
        temporary.join("unknown-write"),
        trash.clone(),
    ]);
    install_directory_drive(&mut set, &root, old, now).await;
    set.cleanup_stale_uploads().await;
    assert_retained_uploads(&multipart, &temporary, &current);
    assert_eq!(fs::read_dir(trash).unwrap().count(), 3);
}

fn create_directories(directories: impl IntoIterator<Item = PathBuf>) {
    for directory in directories {
        fs::create_dir_all(directory).unwrap();
    }
}

async fn install_directory_drive(set: &mut ErasureObjects, root: &TempDriveDirectory, old: Timestamp, now: Timestamp) {
    let mut drive = MemoryDrive::new(0);
    drive.endpoint = new_endpoint(root.0.to_str().unwrap()).unwrap();
    let drive = Arc::new(drive);
    drive
        .write_metadata(
            &Ctx::background(),
            String::new(),
            StoragePath::new(set.sys().multipart(), "retained/legacy-upload"),
            FileInfo { mod_time: old, ..Default::default() },
        )
        .await
        .unwrap();
    drive.set_volume_time(format!("{}/expired-write", set.sys().tmp()), old);
    drive.set_volume_time(format!("{}/active-write", set.sys().tmp()), now);
    set.get_disks = Arc::new(move || vec![Some(drive.clone() as Arc<dyn StorageAPI>)]);
}

fn assert_retained_uploads(multipart: &std::path::Path, temporary: &std::path::Path, current: &str) {
    assert!(!multipart.join("empty-after-cleanup").exists());
    assert!(!multipart.join("retained/legacy-upload").exists());
    assert!(multipart.join("retained").join(current).is_dir());
    assert!(multipart.join("retained/vanished-metadata").is_dir());
    assert!(!temporary.join("expired-write").exists());
    assert!(temporary.join("active-write").is_dir());
    assert!(temporary.join("unknown-write").is_dir());
}
