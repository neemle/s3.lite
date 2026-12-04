use super::super::format_xl::new_xl_storage_unset;
use crate::host::DefaultXlStorageHost;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::new_endpoint;
use std::sync::Arc;
use std::time::Duration;
use crate::domain::kernel::cachevalue;
use super::{mpsc, DiskInfo, Trash};

#[test]
fn the_queued_trash_job_keeps_its_drive_dependencies_alive() {
    let storage = new_xl_storage_unset(
        &new_endpoint("/drive").unwrap(),
        Arc::new(DefaultXlStorageHost::new()),
        SysDirs::standard(),
        Ctx::background().child(),
    );
    let host = Arc::downgrade(&storage.host);
    let disk_info = Arc::downgrade(&storage.disk_info_cache);
    let purge_queue = storage.immediate_purge.downgrade();

    let job = storage.trash_job("/drive/bucket/expired", true, false);
    drop(storage);

    // The deadline worker can retain the job after the caller drops the drive.
    // Inspect the captured ownership without executing the now-detached job.
    let retained = (host.upgrade().is_some(), disk_info.upgrade().is_some(), purge_queue.upgrade().is_some());
    drop(job);
    assert_eq!(retained, (true, true, true));
    assert!(host.upgrade().is_none());
    assert!(disk_info.upgrade().is_none());
    assert!(purge_queue.upgrade().is_none());
}

/// A directory this test makes for itself, taken away again when the test ends.
struct TrashDir(std::path::PathBuf);

impl TrashDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!("s3lite-xl-trash-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("trash")).unwrap();
        Self(path)
    }
}

impl Drop for TrashDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A trash of the drive below `dir` whose DiskInfo cache says what `info` says, and the receiving end of its purge queue.
fn trash_of(dir: &TrashDir, info: DiskInfo) -> (Trash, mpsc::Receiver<String>) {
    let (queue, purges) = mpsc::channel(4);
    let trash = Trash {
        host: Arc::new(DefaultXlStorageHost::new()),
        directory: dir.0.join("trash").to_str().unwrap().to_string(),
        meta_dir: dir.0.to_str().unwrap().to_string(),
        disk_info_cache: cachevalue::new_from_func(Duration::from_secs(60), cachevalue::Opts::default(), Arc::new(move || Ok(info.clone()))),
        immediate_purge: queue,
    };
    (trash, purges)
}

#[test]
fn a_file_moved_to_the_trash_of_an_almost_filled_drive_is_queued_for_purge_at_once() {
    let dir = TrashDir::new("almost-filled");
    let file = dir.0.join("object");
    std::fs::write(&file, b"payload").unwrap();
    let (trash, mut purges) = trash_of(&dir, DiskInfo { free: 1, used: 100, free_inodes: 50, used_inodes: 100, ..Default::default() });

    trash.move_file(file.to_str().unwrap(), false, false).unwrap();

    assert!(!file.exists(), "the file left its place");
    let queued = purges.try_recv().expect("a drive with 1% of its used space free purges the trash target at once");
    assert!(queued.starts_with(trash.directory.as_str()), "the queued target is a name below the trash directory: {queued}");
    assert_eq!(std::fs::read(&queued).unwrap(), b"payload", "the queued target holds the moved file");
    assert!(purges.try_recv().is_err(), "nothing else is queued: a file that is not a directory object has no second target");
}

#[test]
fn a_file_moved_to_the_trash_of_a_drive_with_room_waits_for_the_background_purge() {
    let dir = TrashDir::new("roomy");
    let file = dir.0.join("object");
    std::fs::write(&file, b"payload").unwrap();
    let (trash, mut purges) = trash_of(&dir, DiskInfo { free: 50, used: 100, free_inodes: 50, used_inodes: 100, ..Default::default() });

    trash.move_file(file.to_str().unwrap(), false, false).unwrap();

    assert!(!file.exists(), "the file left its place");
    assert_eq!(std::fs::read_dir(dir.0.join("trash")).unwrap().count(), 1, "the file sits in the trash");
    assert!(purges.try_recv().is_err(), "a drive with room does not purge at once");
}
