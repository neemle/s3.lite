//! Opening a drive under the conditions a server meets: a path that is no drive, a root disk, a failing format
//! file, single-drive mode, O_DIRECT and sync modes, a drive that disappears or is replaced, and the cleanup of the
//! trash.
use crate::common::{
    BUCKET, Drive, ctx, endpoint, format_json, host, is_storage_err, object_version, open_drive,
    rename_in, sys,
};
use s3lite_ports::ports::storage::StorageAPI;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};
use s3lite_ports::ports::storage::{FileSource, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, StorageError as SE};
use s3lite_xl_storage::cmd::{new_xl_storage, new_xl_storage_disk_id_check, OsMetrics};
use s3lite_xl_storage::host::{TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A host whose modes can be set: what the server reads from its configuration.
struct Knobs {
    ci: bool,
    single_drive: bool,
    direct: bool,
    sync: bool,
    testing: bool,
    inline_block: i64,
    max_versions: i64,
    root_threshold: AtomicU64,
    migrate_errno: AtomicI32,
    bus: TraceBus,
    os: OsMetrics,
}

impl Knobs {
    fn new() -> Knobs {
        Knobs {
            ci: true,
            single_drive: false,
            direct: false,
            sync: false,
            testing: false,
            inline_block: 128 * 1024,
            max_versions: i64::MAX,
            root_threshold: AtomicU64::new(0),
            migrate_errno: AtomicI32::new(0),
            bus: s3lite_kernel::domain::kernel::pubsub::new(8),
            os: OsMetrics::default(),
        }
    }
}

#[async_trait]
impl XlStorageHost for Knobs {
    fn is_cicd(&self) -> bool {
        self.ci
    }
    fn is_erasure_sd(&self) -> bool {
        self.single_drive
    }
    fn odirect_enabled(&self) -> bool {
        self.direct
    }
    fn fs_osync(&self) -> bool {
        self.sync
    }
    fn is_testing(&self) -> bool {
        self.testing
    }
    fn inline_block(&self) -> i64 {
        self.inline_block
    }
    fn xl_meta_settings(&self) -> s3lite_types::cmd::XlMetaSettings {
        s3lite_types::cmd::XlMetaSettings { max_versions: self.max_versions, ..Default::default() }
    }
    fn root_disk_threshold(&self) -> u64 {
        self.root_threshold.load(Ordering::SeqCst)
    }
    fn trace(&self) -> TraceBus {
        self.bus.clone()
    }
    fn os_metrics(&self) -> &OsMetrics {
        &self.os
    }
    fn format_migrate(&self, export: &str, sys_dirs: &SysDirs) -> anyhow::Result<(Vec<u8>, std::fs::Metadata)> {
        let errno = self.migrate_errno.load(Ordering::SeqCst);
        if errno != 0 {
            return Err(std::io::Error::from_raw_os_error(errno).into());
        }
        let path = Path::new(export).join(sys_dirs.meta()).join("format.json");
        Ok((std::fs::read(&path)?, std::fs::metadata(&path)?))
    }
}

fn fresh_dir(tag: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    std::env::temp_dir().join(format!("s3lite-xl-life-{tag}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)))
}

/// Opens a drive of `host` at `directory`; the guard removes the directory.
fn open_with(host: Arc<Knobs>, directory: PathBuf, cleanup: bool) -> anyhow::Result<Drive> {
    let xl = new_xl_storage(endpoint(&directory, 0, 0, 0), cleanup, host, sys());
    match xl {
        Ok(xl) => {
            let disk = new_xl_storage_disk_id_check(xl.clone(), false);
            Ok(Drive { dir: directory, xl, disk })
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&directory);
            Err(error)
        }
    }
}

fn write_format(directory: &Path, id: &str) {
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json(id, layout, "SIPMOD+PARITY")).unwrap();
}

// ---- the path of the drive ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_path_that_is_no_directory_or_no_path_at_all_is_no_drive() {
    let mut ep = endpoint(&fresh_dir("nopath"), 0, 0, 0);
    ep.url.path = String::new();
    let error = new_xl_storage(ep, false, Arc::new(Knobs::new()), sys()).err().unwrap();
    assert!(error.to_string().to_lowercase().contains("invalid"), "{error:#}");

    let file = fresh_dir("file");
    std::fs::write(&file, b"x").unwrap();
    let error = open_with(Arc::new(Knobs::new()), file.clone(), false).err().unwrap();
    assert!(is_storage_err(&error, &SE::DiskNotDir), "{error:#}");
    std::fs::remove_file(file).unwrap();

    let long = fresh_dir("long").join("n".repeat(300));
    let error = open_with(Arc::new(Knobs::new()), long, false).err().unwrap();
    assert!(error.to_string().contains("too long") || is_storage_err(&error, &SE::FileNameTooLong), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_directory_with_missing_parents_is_created() {
    let directory = fresh_dir("parents").join("a/b/c");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    assert!(directory.join(".minio.sys/tmp").is_dir());
    let _ = std::fs::remove_dir_all(directory.parent().unwrap().parent().unwrap().parent().unwrap());
    drop(drive);
}

// ---- the root disk ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_is_not_small_enough_for_the_root_disk_threshold_opens_and_one_below_it_is_refused() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(1);
    let drive = open_with(Arc::new(knobs), fresh_dir("rootok"), false).unwrap();
    drop(drive);

    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(u64::MAX);
    let error = open_with(Arc::new(knobs), fresh_dir("rootsmall"), false).err().unwrap();
    assert!(is_storage_err(&error, &SE::DriveIsRoot), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_threshold_the_device_of_the_drive_is_compared_with_the_one_of_the_root() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    // The temporary directory of the tests is a mount of its own, not the root disk.
    let drive = open_with(Arc::new(knobs), fresh_dir("device"), false).unwrap();
    assert!(drive.xl.fs_type.len() > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_turns_into_the_root_disk_reports_it_in_its_disk_info() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.root_threshold = AtomicU64::new(1);
    let knobs = Arc::new(knobs);
    let directory = fresh_dir("turnroot");
    write_format(&directory, "disk-a");
    let drive = open_with(knobs.clone(), directory, false).unwrap();
    drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    knobs.root_threshold.store(u64::MAX, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1100)).await; // the DiskInfo is cached for a second
    let error = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DriveIsRoot), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_single_drive_server_does_not_use_direct_io_and_does_not_check_for_the_root_disk() {
    let mut knobs = Knobs::new();
    knobs.ci = false;
    knobs.single_drive = true;
    knobs.root_threshold = AtomicU64::new(u64::MAX);
    let drive = open_with(Arc::new(knobs), fresh_dir("single"), false).unwrap();
    assert!(!drive.xl.o_direct);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn parts_are_written_through_aligned_direct_io_when_the_server_enables_it() {
    let mut knobs = Knobs::new();
    knobs.direct = true;
    let drive = open_with(Arc::new(knobs), fresh_dir("direct"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    let data: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
    let mut reader = &data[..];
    drive
        .api()
        .create_file(&ctx(), String::new(), StoragePath::new(BUCKET, "o/part.1"), FileSource { size: data.len() as i64, reader: &mut reader })
        .await
        .unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/o/part.1")).unwrap(), data);
    let bigger_meta = vec![5u8; 20_000];
    drive.api().write_all(&ctx(), BUCKET.into(), "big".into(), bigger_meta.clone()).await.unwrap();
    assert_eq!(std::fs::read(drive.path("bucket-a/big")).unwrap(), bigger_meta);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_syncs_the_filesystem_does_so_after_renames_and_counts_it() {
    let mut knobs = Knobs::new();
    knobs.sync = true;
    let knobs = Arc::new(knobs);
    let drive = open_with(knobs.clone(), fresh_dir("osync"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    rename_in(&drive, "stage-1", "obj", &object_version("obj", "", 1_700_000_000)).await.unwrap();
    let report = knobs.os.report();
    assert!(report.life_time_ops.unwrap().get("Sync").copied().unwrap_or(0) >= 1);
}

// ---- the format file at open ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_format_file_that_cannot_be_read_at_open_is_told_by_what_went_wrong() {
    let cases = [
        (libc::ENOENT, None),
        (libc::EACCES, Some(SE::DiskAccessDenied)),
        (libc::EIO, Some(SE::FaultyDisk)),
    ];
    for (errno, want) in cases {
        let knobs = Knobs::new();
        knobs.migrate_errno.store(errno, Ordering::SeqCst);
        let result = open_with(Arc::new(knobs), fresh_dir("migrate"), false);
        match want {
            None => assert!(result.is_ok(), "a missing format file is an unformatted drive"),
            Some(want) => assert!(is_storage_err(&result.err().unwrap(), &want), "errno {errno}"),
        }
    }
    let knobs = Knobs::new();
    knobs.migrate_errno.store(libc::ENOSPC, Ordering::SeqCst);
    let error = open_with(Arc::new(knobs), fresh_dir("migrate"), false).err().unwrap();
    assert!(error.to_string().to_lowercase().contains("space"), "{error:#}");
}

// ---- a drive that disappears or changes under the server ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_disk_info_of_a_drive_that_is_gone_is_disk_not_found() {
    let directory = fresh_dir("gone");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory, false).unwrap();
    std::fs::remove_dir_all(&drive.dir).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await; // the disk ID is cached for a second
    let error = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::DiskNotFound), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_directory_replaced_by_a_file_is_a_corrupted_backend() {
    let directory = fresh_dir("replaced");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    std::fs::write(&directory, b"not a drive").unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::CorruptedBackend), "{error:#}");
    std::fs::remove_file(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unchanged_format_file_keeps_the_cached_id_and_a_moved_drive_is_inconsistent() {
    let directory = fresh_dir("moved");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory.clone(), false).unwrap();
    assert_eq!(drive.xl.get_disk_id().unwrap(), "disk-a");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(drive.xl.get_disk_id().unwrap(), "disk-a", "the file did not change: the cached ID stands");

    // The same drive ID, now at the other place of the layout: this endpoint expects disk-a at position 0.
    let layout: &[&[&str]] = &[&["disk-b", "disk-a"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json("disk-a", layout, "SIPMOD+PARITY")).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let error = drive.xl.get_disk_id().unwrap_err();
    assert!(is_storage_err(&error, &SE::InconsistentDisk), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_with_an_unfinished_healing_tracker_reports_healing_in_its_disk_info() {
    let directory = fresh_dir("healinfo");
    write_format(&directory, "disk-a");
    let drive = open_with(Arc::new(Knobs::new()), directory, false).unwrap();
    let info = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    assert!(!info.healing);
    assert_eq!(info.id, "disk-a");

    let mut tracker = new_healing_tracker();
    tracker.id = "disk-a".to_string();
    let path = drive.path(&format!(".minio.sys/buckets/{HEALING_TRACKER_FILENAME}"));
    std::fs::write(path, tracker.marshal_msg(Vec::new()).unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let info = drive.api().disk_info(&ctx(), DiskInfoOptions::default()).await.unwrap();
    assert!(info.healing, "the tracker says the drive is being healed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disk_info_cache_that_outlives_its_drive_reports_an_error() {
    let drive = open_drive("cacheoutlive");
    let cache = drive.xl.disk_info_cache.clone();
    let xl = drive.xl.clone();
    drop(drive);
    drop(xl);
    let error = cache.get_with_ctx().unwrap_err();
    assert!(error.to_string().contains("dropped"), "{error:#}");
}

// ---- the trash ----

/// What is in the trash apart from the probe file of the O_DIRECT check made when the drive was opened.
fn purgeable_entries(drive: &Drive) -> usize {
    std::fs::read_dir(drive.path(".minio.sys/tmp/.trash"))
        .unwrap()
        .filter(|entry| !entry.as_ref().unwrap().file_name().to_string_lossy().starts_with(".writable-check-"))
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_immediate_delete_of_a_tree_is_purged_from_the_trash_in_the_background() {
    let drive = open_with(Arc::new(Knobs::new()), fresh_dir("trash"), true).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    for path in ["tree/a/1", "tree/a/2", "tree/b/3"] {
        drive.api().write_all(&ctx(), BUCKET.into(), path.into(), vec![1u8; 100]).await.unwrap();
    }
    let options = DeleteOptions { recursive: true, immediate: true, ..Default::default() };
    drive.api().delete(&ctx(), BUCKET.into(), "tree".into(), options).await.unwrap();
    assert!(!drive.path("bucket-a/tree").exists());

    let mut waited = 0;
    while purgeable_entries(&drive) > 0 && waited < 100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        waited += 1;
    }
    assert_eq!(purgeable_entries(&drive), 0, "the purge emptied the trash");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_purge_queue_makes_the_delete_purge_in_the_foreground() {
    // The queue of a test host holds one entry and nobody drains it (no cleanup task): the second delete purges itself.
    let drive = open_with(Arc::new(Knobs::new()), fresh_dir("trashfull"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    for name in ["one", "two", "three"] {
        drive.api().write_all(&ctx(), BUCKET.into(), format!("{name}/f"), vec![1u8; 10]).await.unwrap();
        let options = DeleteOptions { recursive: true, immediate: true, ..Default::default() };
        drive.api().delete(&ctx(), BUCKET.into(), name.into(), options).await.unwrap();
    }
    let left = purgeable_entries(&drive);
    assert!(left <= 1, "only the entry that is queued is still there: {left}");
}

// ---- limits and modes of the server that show in what the drive does ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_beyond_the_limit_of_the_server_is_refused_and_leaves_the_object_as_it_was() {
    let mut knobs = Knobs::new();
    knobs.max_versions = 2;
    let drive = open_with(Arc::new(knobs), fresh_dir("maxversions"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    for (index, stage) in ["s1", "s2"].into_iter().enumerate() {
        let file_info = object_version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_000 + index as i64);
        rename_in(&drive, stage, "obj", &file_info).await.unwrap();
    }
    let third = object_version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_100);
    let error = rename_in(&drive, "s3", "obj", &third).await.unwrap_err();
    assert!(is_storage_err(&error, &SE::MaxVersionsExceeded), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_with_many_versions_commits_without_the_healing_signature() {
    let drive = open_with(Arc::new(Knobs::new()), fresh_dir("manyversions"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    let mut last = None;
    for index in 0..12 {
        let file_info = object_version("obj", &uuid::Uuid::new_v4().to_string(), 1_700_000_000 + index);
        last = Some(rename_in(&drive, &format!("stage-{index}"), "obj", &file_info).await.unwrap());
    }
    assert!(last.unwrap().sign.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_inline_block_of_the_server_decides_which_small_parts_are_read_along() {
    let mut knobs = Knobs::new();
    knobs.inline_block = 0; // not configured: the default of 128 KiB
    let drive = open_with(Arc::new(knobs), fresh_dir("inlineblock"), false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    let version_id = uuid::Uuid::new_v4().to_string();
    rename_in(&drive, "stage-1", "obj", &object_version("obj", &version_id, 1_700_000_000)).await.unwrap();
    let loc = s3lite_ports::ports::storage::VersionLoc {
        origvolume: String::new(),
        path: StoragePath::new(BUCKET, "obj"),
        version_id,
    };
    let options = s3lite_types::reloc::xl_consts::ReadOptions { read_data: true, ..Default::default() };
    let read = drive.api().read_version(&ctx(), loc, options).await.unwrap();
    assert_eq!(read.data.map(|data| data.len()), Some(1000));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_syncing_server_syncs_after_the_rename_of_a_legacy_metadata_file_too() {
    let mut knobs = Knobs::new();
    knobs.sync = true;
    knobs.testing = true;
    let knobs = Arc::new(knobs);
    let directory = fresh_dir("legacysync");
    std::fs::create_dir_all(directory.join(".minio.sys")).unwrap();
    let layout: &[&[&str]] = &[&["disk-a", "disk-b"]];
    std::fs::write(directory.join(".minio.sys/format.json"), format_json("disk-a", layout, "CRCMOD")).unwrap();
    let drive = open_with(knobs.clone(), directory, false).unwrap();
    drive.api().make_vol(&ctx(), BUCKET.to_string()).await.unwrap();
    std::fs::create_dir_all(drive.path("bucket-a/old")).unwrap();
    std::fs::write(drive.path("bucket-a/old/xl.json"), crate::legacy::XL_JSON).unwrap();
    rename_in(&drive, "stage-1", "old", &object_version("old", "", 1_700_000_000)).await.unwrap();
    let syncs = knobs.os.report().life_time_ops.unwrap().get("Sync").copied().unwrap_or(0);
    assert!(syncs >= 2, "the metadata rename and the commit both synced: {syncs}");
}
