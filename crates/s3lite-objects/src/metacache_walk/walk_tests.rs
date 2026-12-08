use super::{WalkDirOptions, xl_storage_walk_dir};
use super::constants::{EXT4, XFS};
use super::walk_dir_state::legacy_fs_of;
use super::directory_listing::DirectoryListing;
use crate::cmd::{ListPathOptions, StorageAPI, StorageError, XL_STORAGE_FORMAT_FILE, XlMetaV2};
use crate::ErasureObjects;
use crate::object_version_revision_tests::object_info;
use crate::restore_generation_tests::erasure_set;
use crate::metacache_walk::WalkDirState;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::objnames::encode_dir_object;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_metacache::cmd::{MetaCacheEntry, ReadFilter, WalkDirWriter, new_metacache_reader};
use s3lite_types::cmd::new_endpoint;
use s3lite_xl_storage::cmd::{OsMetrics, XlStorage, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{DefaultXlStorageHost, TraceBus, XlStorageHost};
use std::io::Cursor;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

const BUCKET: &str = "reports";

struct LocalDriveHost(DefaultXlStorageHost);

#[async_trait::async_trait]
impl XlStorageHost for LocalDriveHost {
    fn is_cicd(&self) -> bool {
        true
    }

    fn is_erasure_sd(&self) -> bool {
        true
    }

    fn trace(&self) -> TraceBus {
        self.0.trace()
    }

    fn os_metrics(&self) -> &OsMetrics {
        self.0.os_metrics()
    }

    async fn walk_dir(&self, disk: &XlStorage, ctx: &Ctx, options: WalkDirOptions, output: WalkDirWriter) -> anyhow::Result<()> {
        xl_storage_walk_dir(disk, ctx, options, output).await
    }
}

struct LocalDirectory(PathBuf);

impl Drop for LocalDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl LocalDirectory {
    fn drive() -> (Self, Arc<XlStorage>) {
        Self::drive_with_distribution("SIPMOD+PARITY")
    }

    fn drive_with_distribution(distribution: &str) -> (Self, Arc<XlStorage>) {
        let id = uuid::Uuid::new_v4();
        let path = std::env::temp_dir().join(format!("s3lite-object-walk-{id}"));
        std::fs::create_dir(&path).unwrap();
        let directory = Self(path);
        let sys = SysDirs::standard();
        let system_dir = directory.0.join(sys.meta());
        std::fs::create_dir(&system_dir).unwrap();
        let format = format!(
            r#"{{"version":"1","format":"xl","id":"unit-walk-deployment","xl":{{"version":"3","this":"{id}","sets":[["{id}"]],"distributionAlgo":"{distribution}"}}}}"#,
        );
        std::fs::write(system_dir.join("format.json"), format).unwrap();
        std::fs::create_dir(directory.0.join(BUCKET)).unwrap();

        let mut endpoint = new_endpoint(directory.0.to_str().unwrap()).unwrap();
        endpoint.pool_idx = 0;
        endpoint.set_idx = 0;
        endpoint.disk_idx = 0;
        let host = Arc::new(LocalDriveHost(DefaultXlStorageHost::new()));
        let drive = new_xl_storage(endpoint, false, host, sys).unwrap();
        (directory, drive)
    }

    fn write_object(&self, key: &str) {
        let object_dir = self.0.join(BUCKET).join(encode_dir_object(key));
        std::fs::create_dir_all(&object_dir).unwrap();
        let mut info = object_info();
        info.name = key.to_string();
        let mut metadata = XlMetaV2::default();
        metadata.add_version(info).unwrap();
        std::fs::write(object_dir.join(XL_STORAGE_FORMAT_FILE), metadata.append_to(Vec::new()).unwrap()).unwrap();
    }

    fn online_drive() -> (Self, Arc<dyn StorageAPI>) {
        let (directory, disk) = Self::drive();
        let disk_id = disk.get_disk_id().unwrap();
        let disk = new_xl_storage_disk_id_check(disk, false);
        disk.set_disk_id(&disk_id);
        (directory, disk)
    }
}

async fn listing(drive: &XlStorage, options: WalkDirOptions) -> Vec<MetaCacheEntry> {
    let (mut read, write) = tokio::io::duplex(16 << 10);
    let ctx = Ctx::background();
    let (walked, buffer) = tokio::join!(xl_storage_walk_dir(drive, &ctx, options, Box::new(write)), async {
        let mut buffer = Vec::new();
        read.read_to_end(&mut buffer).await.unwrap();
        buffer
    });
    walked.unwrap();
    let filter = ReadFilter { incl_deleted: true, incl_dirs: true, incl_versions: true, prefix: "" };
    let (entries, end) = new_metacache_reader(Box::new(Cursor::new(buffer))).read_n(-1, filter);
    assert!(s3lite_errkit::is_stream_end(&end.unwrap()));
    entries.entries.0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_orders_objects_and_common_prefixes_and_skips_unstored_objects() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["year/2025/report.csv", "year/2024/report.csv", "archive/"] {
        directory.write_object(key);
    }
    std::fs::create_dir(directory.0.join(BUCKET).join("empty")).unwrap();
    std::fs::write(directory.0.join(BUCKET).join("leftover.tmp"), b"not object metadata").unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let listed = listing(&drive, options.clone()).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["archive/", "year/"]);
    assert!(!listed[0].metadata.is_empty());
    assert!(listed[1].metadata.is_empty());

    let listed = listing(&drive, WalkDirOptions { recursive: true, ..options }).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["archive/", "year/", "year/2024/", "year/2024/report.csv", "year/2025/", "year/2025/report.csv"]);
    assert!(!listed[5].metadata.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_resumes_from_the_marker_and_stops_after_one_object() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["archive/report.csv", "year/2024/report.csv", "year/2025/report.csv", "year/2026/report.csv"] {
        directory.write_object(key);
    }
    let options = WalkDirOptions {
        bucket: BUCKET.into(),
        filter_prefix: "year".into(),
        forward_to: "year/2025/report.csv".into(),
        recursive: true,
        limit: 1,
        ..Default::default()
    };
    let listed = listing(&drive, options).await;
    let names: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["year/", "year/2025/", "year/2025/report.csv"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_local_walker_handles_a_base_that_is_an_object_or_a_directory_marker() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("report.csv");
    directory.write_object("archive/");
    for name in ["report.csv", "archive/"] {
        let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: name.into(), ..Default::default() };
        let listed = listing(&drive, options).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, name);
        assert!(!listed[0].metadata.is_empty());
    }

    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "report.csv/".into(), ..Default::default() };
    let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unavailable_volume_or_canceled_request_ends_the_drive_walk() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let absent = WalkDirOptions { bucket: "absent-reports".into(), ..Default::default() };
    let error = xl_storage_walk_dir(&drive, &ctx, absent, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));

    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    ctx.cancel();
    let error = xl_storage_walk_dir(&drive, &ctx, options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_gone_prefix_is_empty_unless_the_caller_requested_a_missing_error() {
    let (_directory, drive) = LocalDirectory::drive();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "deleted/".into(), ..Default::default() };
    assert!(listing(&drive, options.clone()).await.is_empty());

    let options = WalkDirOptions { report_not_found: true, ..options };
    let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_set_listing_keeps_names_with_quorum_and_skips_a_minority_copy() {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for position in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("2025/report.csv");
        if position == 0 {
            directory.write_object("2025/incomplete.csv");
        }
        if position < 2 {
            directory.write_object("2025/quorum.csv");
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));
    let ctx = Ctx::background();
    let options = ListPathOptions {
        bucket: BUCKET.into(),
        base_dir: "2025/".into(),
        ask_disks: "auto".into(),
        recursive: true,
        versioned: true,
        limit: 2,
        stop_disk_at_limit: true,
        ..Default::default()
    };
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let status = set.list_path(&ctx, options, &sender).await;
    assert!(status.is_ok() || status.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{status:?}");
    drop(sender);
    let mut names = Vec::new();
    while let Some(entry) = receiver.recv().await {
        names.push(entry.name);
    }
    assert_eq!(names, ["2025/quorum.csv", "2025/report.csv"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_larger_set_can_list_with_a_one_drive_quorum() {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for _ in 0..8 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("year/report.csv");
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));
    let ctx = Ctx::background();
    let options = ListPathOptions { bucket: BUCKET.into(), base_dir: "year/".into(), ask_disks: "disk".into(), ..Default::default() };
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let result = set.list_path(&ctx, options, &send).await;
    assert!(result.is_ok() || result.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{result:?}");
    drop(send);
    let entry = receive.recv().await.unwrap();
    assert_eq!(entry.name, "year/report.csv");
    assert!(!entry.metadata.is_empty());
    assert!(receive.recv().await.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn recursive_heal_visits_agreed_and_partial_entries_and_single_object_heal_is_exact() {
    use crate::{HealListing, admin_types::HEAL_DEEP_SCAN};
    use std::sync::Mutex;

    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for position in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        directory.write_object("2025/report.csv");
        if position == 0 {
            directory.write_object("2025/report.csv.bak");
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = erasure_set(disks);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let heal: crate::HealEntryFn = Arc::new({
        let seen = seen.clone();
        move |bucket, entry, scan| {
            let seen = seen.clone();
            Box::pin(async move {
                assert_eq!(bucket, BUCKET);
                assert_eq!(scan, HEAL_DEEP_SCAN);
                seen.lock().unwrap().push(entry.name);
                Ok(())
            })
        }
    });
    let ctx = Ctx::background();
    let recursive = HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: HEAL_DEEP_SCAN,
    };
    set.list_and_heal(&ctx, recursive, heal.clone()).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["2025/report.csv", "2025/report.csv.bak"]);

    seen.lock().unwrap().clear();
    let exact = HealListing {
        bucket: BUCKET,
        prefix: "2025/report.csv",
        recursive: false,
        scan_mode: HEAL_DEEP_SCAN,
    };
    set.list_and_heal(&ctx, exact, heal).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), ["2025/report.csv"]);

    let failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let failing_heal: crate::HealEntryFn = Arc::new({
        let failed = failed.clone();
        move |_, _, _| {
            failed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Err(anyhow::anyhow!("heal request failed on this object")) })
        }
    });
    let recursive = HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: HEAL_DEEP_SCAN,
    };
    let stopped = set.list_and_heal(&ctx, recursive, failing_heal).await.unwrap_err();
    assert!(stopped.to_string().contains("context canceled"), "{stopped:#}");
    assert_eq!(failed.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_heal_listing_requires_a_drive_that_is_not_itself_being_healed() {
    let set = erasure_set(vec![None, None, None, None]);
    let listing = crate::HealListing {
        bucket: BUCKET,
        prefix: "2025/",
        recursive: true,
        scan_mode: crate::admin_types::HEAL_DEEP_SCAN,
    };
    let error = set
        .list_and_heal(
            &Ctx::background(),
            listing,
            Arc::new(|_, _, _| panic!("no drive can list an entry")),
        )
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "listAndHeal: No non-healing drives found");
}

fn heal_drive_set() -> (crate::ErasureObjects, Vec<LocalDirectory>) {
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    let mut endpoints = Vec::new();
    for _ in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        std::fs::create_dir_all(directory.0.join(SysDirs::standard().tmp())).unwrap();
        endpoints.push(disk.endpoint());
        directories.push(directory);
        disks.push(Some(disk));
    }
    let mut set = erasure_set(disks);
    set.get_endpoints = Arc::new(move || endpoints.clone());
    (set, directories)
}

async fn write_streamed_report(
    set: &crate::ErasureObjects,
    size: usize,
) -> (crate::ObjectOptions, crate::FileInfo, Vec<u8>) {
    use crate::{ObjectOptions, internal::hash};
    use s3lite_ports::ports::object::ObjectRef;
    use s3lite_types::reloc::readers::new_put_obj_reader;

    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let data: Vec<_> = (0..size).map(|offset| (offset % 251) as u8).collect();
    let source = hash::new_reader(
        &ctx,
        Box::new(hash::PlainReader(Box::new(Cursor::new(data.clone())))),
        hash::Options {
            size: data.len() as i64,
            actual_size: data.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let stored = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(source)),
            options.clone(),
        )
        .await
        .unwrap();
    let version = ObjectOptions {
        version_id: stored.version_id,
        ..options
    };
    let (file, _, _) = set
        .get_object_file_info(object.bucket, object.object, &version, false)
        .await
        .unwrap();
    assert!(!file.inline_data());
    (version, file, data)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn deep_heal_replaces_the_corrupt_streamed_shard() {
    use crate::admin_types::{DRIVE_STATE_CORRUPT, DRIVE_STATE_OK, HEAL_DEEP_SCAN, HealOpts};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let (version, file, data) = write_streamed_report(&set, 48 * 1024).await;
    let ctx = Ctx::background();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let part = directories[1]
        .0
        .join(BUCKET)
        .join(object.object)
        .join(file.data_dir)
        .join("part.1");
    let intact = std::fs::read(&part).unwrap();
    let mut corrupt = intact.clone();
    corrupt[0] ^= 0xff;
    std::fs::write(&part, corrupt).unwrap();

    let options = HealOpts {
        scan_mode: HEAL_DEEP_SCAN,
        ..Default::default()
    };
    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, options).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(reported.before.drives[1].state, DRIVE_STATE_CORRUPT);
    assert_eq!(reported.after.drives[1].state, DRIVE_STATE_OK);
    assert_eq!(std::fs::read(part).unwrap(), intact);
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), version)
        .await
        .unwrap();
    let mut read = Vec::new();
    opened.reader.read_to_end(&mut read).await.unwrap();
    assert_eq!(read, data);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn heal_removes_a_version_with_too_many_missing_shards_only_after_a_dry_run() {
    use crate::{admin_types::{DRIVE_STATE_MISSING, DRIVE_STATE_OK, HealOpts}, is_err_version_not_found};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let (version, file, _) = write_streamed_report(&set, 768 * 1024).await;
    let object = ObjectRef::new(BUCKET, "report.csv");
    let roots: Vec<_> = directories.iter().map(|directory| directory.0.join(object.bucket).join(object.object)).collect();
    for directory in &roots[..3] {
        std::fs::remove_file(directory.join(&file.data_dir).join("part.1")).unwrap();
    }

    let ctx = Ctx::background();
    let dry_run = HealOpts { dry_run: true, ..Default::default() };
    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, dry_run).await;
    assert!(error.is_none(), "{error:?}");
    assert!(reported.before.drives[..3].iter().all(|drive| drive.state == DRIVE_STATE_MISSING));
    assert_eq!(reported.before.drives[3].state, DRIVE_STATE_OK);
    assert!(roots.iter().all(|directory| directory.join(XL_STORAGE_FORMAT_FILE).is_file()));

    let (_, error) = set.heal_object(&ctx, object, &version.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(is_err_version_not_found(&error), "{error:#}");
    let error = set.get_object_info(object.bucket, object.object, version).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");
    assert!(roots.iter().all(|directory| !directory.join(XL_STORAGE_FORMAT_FILE).exists()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reads_and_heals_refuse_a_version_from_a_different_erasure_set_layout() {
    use crate::{FileInfoOpts, ObjectOptions, admin_types::HealOpts, get_file_info, new_file_info};
    use s3lite_ports::ports::object::ObjectRef;

    let (set, directories) = heal_drive_set();
    let object = ObjectRef::new(BUCKET, "report.csv");
    let mut info = object_info();
    info.erasure = new_file_info(object.object, 3, 2).erasure;
    info.transition_status = crate::internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    let roots: Vec<_> = directories.iter().map(|directory| directory.0.join(object.bucket).join(object.object)).collect();
    for (index, root) in roots[..3].iter().enumerate() {
        let mut shard = info.clone();
        shard.erasure.index = info.erasure.distribution[index];
        let mut metadata = XlMetaV2::default();
        metadata.add_version(shard).unwrap();
        std::fs::create_dir(root).unwrap();
        std::fs::write(root.join(XL_STORAGE_FORMAT_FILE), metadata.append_to(Vec::new()).unwrap()).unwrap();
    }

    let options = ObjectOptions { version_id: info.version_id.clone(), versioned: true, ..Default::default() };
    let error = set.get_object_info(object.bucket, object.object, options).await.unwrap_err();
    assert!(error.to_string().contains("unexpected file distribution"), "{error:#}");
    let (_, error) = set.heal_object(&Ctx::background(), object, &info.version_id, HealOpts::default()).await;
    let error = error.unwrap();
    assert!(error.to_string().contains("unexpected file distribution"), "{error:#}");

    for root in &roots[..3] {
        let bytes = std::fs::read(root.join(XL_STORAGE_FORMAT_FILE)).unwrap();
        let kept = get_file_info(&bytes, object.bucket, object.object, &info.version_id, FileInfoOpts::default()).unwrap();
        assert_eq!(kept.erasure.distribution, info.erasure.distribution);
        assert_eq!(kept.transition_version_id, info.transition_version_id);
    }
    assert!(!roots[3].exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn healing_an_archived_version_removes_shards_from_the_drive_that_missed_the_transition() {
    use crate::admin_types::{DRIVE_STATE_MISSING, DRIVE_STATE_OK, HealOpts};
    use crate::internal::bucket::lifecycle;
    use s3lite_ports::ports::object::ObjectRef;
    use s3lite_ports::ports::storage::{DeleteVersionOpts, StoragePath, VersionLoc};

    let (set, directories) = heal_drive_set();
    let (version, mut file, _) = write_streamed_report(&set, 768 * 1024).await;
    let object = ObjectRef::new(BUCKET, "report.csv");
    let path = StoragePath::new(object.bucket, object.object);
    let stale_part = directories[3].0.join(object.bucket).join(object.object).join(&file.data_dir).join("part.1");
    file.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    file.transition_tier = "archive".into();
    file.transitioned_obj_name = "archive-key".into();
    file.transition_version_id = "remote-revision-1".into();
    let drives = set.get_disks();
    let ctx = Ctx::background();
    for drive in drives[..3].iter().flatten() {
        let options = DeleteVersionOpts { force_del_marker: false, opts: crate::DeleteOptions::default() };
        drive.delete_version(&ctx, path.clone(), file.clone(), options).await.unwrap();
    }
    assert!(stale_part.is_file());

    let (reported, error) = set.heal_object(&ctx, object, &version.version_id, HealOpts::default()).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(reported.before.drives[3].state, DRIVE_STATE_MISSING);
    assert_eq!(reported.after.drives[3].state, DRIVE_STATE_OK);
    assert!(!stale_part.exists());
    let location = VersionLoc { path, version_id: version.version_id, ..Default::default() };
    let healed = drives[3].as_ref().unwrap().read_version(&ctx, location, crate::ReadOptions::default()).await.unwrap();
    assert!(healed.is_remote());
    assert_eq!(healed.transitioned_obj_name, file.transitioned_obj_name);
    assert_eq!(healed.transition_version_id, file.transition_version_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn trash_cleanup_removes_only_staged_deletions_on_the_local_drive() {
    let (directory, disk) = LocalDirectory::online_drive();
    directory.write_object("kept.csv");
    let sys = SysDirs::standard();
    let trash = directory.0.join(sys.trash());
    std::fs::create_dir_all(trash.join("deleted-version")).unwrap();
    std::fs::write(trash.join("deleted-version").join("part.1"), b"removed version").unwrap();
    std::fs::write(trash.join("old-file"), b"removed metadata").unwrap();

    let set = erasure_set(vec![Some(disk), None, None, None]);
    set.cleanup_deleted_objects(&Ctx::background()).await;
    assert_eq!(std::fs::read_dir(trash).unwrap().count(), 0);
    let live = directory.0.join(BUCKET).join("kept.csv").join(XL_STORAGE_FORMAT_FILE);
    assert!(live.is_file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_on_a_legacy_drive_can_list_the_xl_json_of_an_unmigrated_object() {
    use crate::{FileInfoOpts, XL_STORAGE_FORMAT_FILE_V1, get_file_info};

    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let key = "year/report.csv";
    let location = directory.0.join(BUCKET).join(key);
    std::fs::create_dir_all(&location).unwrap();
    let metadata = br#"{
        "version":"1.0.1","format":"xl","stat":{"size":4,"modTime":"2023-11-14T22:13:20Z"},
        "erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,
                   "blockSize":1048576,"index":1,"distribution":[1,2,3,4]},
        "s3lite":{"release":"RELEASE.2021-12-10T23-03-39Z"},
        "meta":{"content-type":"text/csv"},
        "parts":[{"number":1,"size":4,"actualSize":4}]
    }"#;
    std::fs::write(location.join(XL_STORAGE_FORMAT_FILE_V1), metadata).unwrap();
    for base in ["year/", key] {
        let options = WalkDirOptions {
            bucket: BUCKET.into(),
            base_dir: base.into(),
            recursive: true,
            ..Default::default()
        };
        let entries = listing(&drive, options).await;
        let [entry] = entries.as_slice() else { panic!("one legacy object in the directory") };
        assert_eq!(entry.name, key);
        assert_eq!(entry.metadata, metadata);
        let info = get_file_info(&entry.metadata, BUCKET, key, "null", FileInfoOpts::default()).unwrap();
        assert!(info.xlv1);
        assert_eq!(info.size, 4);
        assert_eq!(info.metadata["content-type"], "text/csv");
    }
}

#[tokio::test]
async fn a_walk_ends_when_the_client_cancels_with_a_full_result_channel() {
    let (directory, drive) = LocalDirectory::drive();
    for name in ["april.csv", "may.csv", "june.csv"] {
        directory.write_object(name);
    }
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let mut walk = std::pin::pin!(super::WalkDirState::new(&drive, &ctx, &options, send, volume).walk());
    let wait_for_first_entry = std::future::poll_fn(|task| {
        assert!(walk.as_mut().poll(task).is_pending(), "the one-entry channel is full");
        if receive.is_empty() { std::task::Poll::Pending } else { std::task::Poll::Ready(()) }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), wait_for_first_entry).await.unwrap();
    ctx.cancel();

    let error = walk.await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert_eq!(receive.try_recv().unwrap().name, "april.csv");
    assert!(receive.try_recv().is_err());
}

#[tokio::test]
async fn a_walk_keeps_prefixes_when_xl_meta_is_a_directory_and_skips_unreadable_metadata() {
    let (directory, drive) = LocalDirectory::drive();
    let bucket = directory.0.join(BUCKET);
    std::fs::create_dir_all(bucket.join("year").join(XL_STORAGE_FORMAT_FILE)).unwrap();
    directory.write_object("year/2026.csv");
    directory.write_object("damaged");
    let damaged = bucket.join("damaged").join(XL_STORAGE_FORMAT_FILE);
    let mut bytes = std::fs::read(&damaged).unwrap();
    bytes.truncate(9);
    std::fs::write(damaged, bytes).unwrap();
    let abandoned = bucket.join(encode_dir_object("abandoned/"));
    std::fs::create_dir(&abandoned).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), ..Default::default() }).await;
    let [prefix] = entries.as_slice() else { panic!("only the readable prefix should be returned") };
    assert_eq!(prefix.name, "year/");
    assert!(prefix.metadata.is_empty());
}

#[tokio::test]
async fn a_walk_drops_metadata_that_vanishes_after_the_drive_lists_it() {
    use crate::XL_STORAGE_FORMAT_FILE_V1;

    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let bucket = directory.0.join(BUCKET);
    let volume = bucket.to_str().unwrap().to_owned();
    directory.write_object("report.csv");
    let object_dir = bucket.join("report.csv");
    let latest = object_dir.join(XL_STORAGE_FORMAT_FILE);
    let legacy = object_dir.join(XL_STORAGE_FORMAT_FILE_V1);
    std::fs::write(&legacy, b"old metadata").unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    for path in [&legacy, &latest] {
        assert!(path.is_file());
        std::fs::remove_file(path).unwrap();
    }
    assert!(walker.send_root_xl_meta("report.csv", XL_STORAGE_FORMAT_FILE).await.is_none());
    assert!(walker.send_root_legacy_meta("report.csv", XL_STORAGE_FORMAT_FILE_V1).await.is_none());
    assert!(matches!(receive.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn a_walk_skips_an_xl_meta_that_was_cut_short_while_it_was_written() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let object_dir = directory.0.join(BUCKET).join("half-written.csv");
    std::fs::create_dir_all(&object_dir).unwrap();
    // The header of metadata version 1.1 and a metadata bin16 that claims 1000 bytes, and the file ends right there.
    std::fs::write(object_dir.join(XL_STORAGE_FORMAT_FILE), [b'X', b'L', b'2', b' ', 1, 0, 1, 0, 0xc5, 0x03, 0xe8]).unwrap();

    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(2);
    let mut walker = WalkDirState::new(&drive, &ctx, &options, send, volume.clone());

    let err = walker.read_xl_meta(path_join(&[&volume, "half-written.csv", XL_STORAGE_FORMAT_FILE])).await.unwrap_err();
    assert!(s3lite_errkit::is_end_or_truncated(&err), "the drive keeps the io failure that says the file was cut short: {err:#}");
    assert!(walker.send_root_xl_meta("half-written.csv", XL_STORAGE_FORMAT_FILE).await.is_none(), "a metadata file cut short is skipped, not sent");
    assert!(receive.try_recv().is_err(), "and the walk hands the caller nothing for it");
}

#[tokio::test]
async fn a_folder_whose_scan_failed_is_reported_and_the_walk_goes_on() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "deleted/".into(), report_not_found: true, recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    walker.visit_directory_logging_scan_error("deleted/".to_string()).await.unwrap();

    assert_eq!(receive.try_recv().unwrap().name, "deleted/", "the folder itself is still reported to the caller");
    assert!(receive.try_recv().is_err(), "a folder that cannot be listed contributes no names");
}

#[tokio::test]
async fn a_canceled_request_stops_flushing_the_folders_left_on_the_stack() {
    let (directory, drive) = LocalDirectory::drive();
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    ctx.cancel();

    let error = walker.flush_directories(&mut vec!["year/".to_string()]).await.unwrap_err();

    assert!(s3lite_ctx::is_canceled(&error), "{error:#}");
    assert!(receive.try_recv().is_err(), "the canceled folder is never sent");
}

#[tokio::test]
async fn a_walk_of_the_system_volume_is_never_access_checked() {
    let (_directory, drive) = LocalDirectory::drive();
    let sys = SysDirs::standard();
    let options = WalkDirOptions { bucket: sys.meta().into(), ..Default::default() };

    let entries = listing(&drive, options).await;

    assert!(entries.iter().all(|entry| !entry.name.is_empty()), "the system volume is walked without a stat of its own");
}

// The state of a walk over a drive, without running the walk itself.
fn walk_state<'a>(drive: &'a XlStorage, ctx: &'a Ctx, options: &'a WalkDirOptions) -> (WalkDirState<'a>, tokio::sync::mpsc::Sender<MetaCacheEntry>) {
    let (out, _kept) = tokio::sync::mpsc::channel(1);
    let volume_dir = drive.get_vol_dir(&options.bucket).unwrap();
    (WalkDirState::new(drive, ctx, options, out.clone(), volume_dir), out)
}

#[tokio::test]
async fn a_forward_marker_names_the_next_name_of_the_directory_it_points_into() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), forward_to: "year/2025/report.csv".into(), ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    assert_eq!(walker.forward_component("year/"), "2025", "the next name inside the directory");
    assert_eq!(walker.forward_component("year/2025/"), "report.csv");
    // A marker that points below the directory rather than inside it keeps the slash that follows.
    assert_eq!(walker.forward_component("year"), "/2025/report.csv");
    assert_eq!(walker.forward_component("archive/"), String::new(), "the marker is in another directory");
}

#[tokio::test]
async fn a_listing_failure_that_is_not_a_missing_folder_only_leaves_a_log() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), report_not_found: true, ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    let broken = anyhow::Error::new(StorageError::FaultyDisk);
    assert!(walker.listing_failure(&broken, "year/").is_ok(), "a faulty drive is not a missing folder");

    let missing = anyhow::Error::new(StorageError::FileNotFound);
    let reported = walker.listing_failure(&missing, "year/").unwrap_err();
    assert!(s3lite_errkit::has(&reported, &StorageError::FileNotFound), "the caller asked about a missing base");

    assert!(walker.listing_failure(&missing, "year/2024/").is_ok(), "only the base directory of the listing is reported");
    assert!(walker.listing_failure(&anyhow::Error::new(StorageError::VolumeNotFound), "year/").is_ok());
}

#[tokio::test]
async fn an_empty_directory_ends_the_walk_of_that_directory() {
    let (directory, drive) = LocalDirectory::drive();
    std::fs::create_dir(directory.0.join(BUCKET).join("empty")).unwrap();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "empty/".into(), ..Default::default() };
    let (walker, _out) = walk_state(&drive, &ctx, &options);

    let listed = walker.list_entries("empty/").await;

    assert!(matches!(listed, ControlFlow::Break(Ok(()))), "an empty folder has no name to classify");
}

#[tokio::test]
async fn a_canceled_request_stops_classifying_the_listed_names() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);
    ctx.cancel();
    let mut listing = DirectoryListing::new("", String::new());

    let done = walker.classify_entry(&mut listing, "report.csv".to_string()).await;

    assert!(matches!(done, ControlFlow::Break(Err(_))), "the walk ends with the reason the request is done");
}

#[test]
fn only_the_two_filesystems_that_keep_names_as_given_are_not_legacy() {
    assert!(!legacy_fs_of(XFS), "XFS stores every name exactly as it was given");
    assert!(!legacy_fs_of(EXT4), "ext4 stores every name exactly as it was given");
    assert!(legacy_fs_of("overlayfs"), "any other filesystem of a drive needs the legacy names");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_base_directory_whose_xl_meta_is_a_folder_is_not_taken_for_an_object() {
    let (directory, drive) = LocalDirectory::drive();
    let bucket = directory.0.join(BUCKET);
    std::fs::create_dir_all(bucket.join("year").join(XL_STORAGE_FORMAT_FILE)).unwrap();
    directory.write_object("year/2026.csv");

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("the base is listed as a folder, not sent as an object") };
    assert_eq!(entry.name, "year/2026.csv");
    assert!(!entry.metadata.is_empty(), "the object below the base is read as usual");
}

#[tokio::test]
async fn a_listing_counts_only_indexed_metadata_that_shows_a_version() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), limit: 3, ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);

    walker.count_returned(b"not an xl.meta at all");
    assert_eq!(walker.objects_returned, 0, "a name whose metadata is not indexed v2 is not an object of the listing");

    let hidden = XlMetaV2::default().append_to(Vec::new()).unwrap();
    assert!(
        s3lite_types::cmd::is_indexed_meta_v2(&hidden).unwrap().0.is_some_and(|versions| versions.all_hidden(true)),
        "a metadata that holds no version shows nothing of the object"
    );
    walker.count_returned(&hidden);
    assert_eq!(walker.objects_returned, 0, "an object with no version to show is not counted against the limit");

    let mut stored = XlMetaV2::default();
    stored.add_version(object_info()).unwrap();
    walker.count_returned(&stored.append_to(Vec::new()).unwrap());
    assert_eq!(walker.objects_returned, 1, "a stored version is one object of the listing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_walker_stops_at_the_limit_before_the_next_listed_name() {
    let (directory, drive) = LocalDirectory::drive();
    for key in ["year/2026.csv", "year/2027.csv"] {
        directory.write_object(key);
    }
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), base_dir: "year/".into(), limit: 1, ..Default::default() };
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    walker.scan_directory("year/".to_string()).await.unwrap();

    assert_eq!(walker.objects_returned, 1, "the first object of the folder filled the limit of one");
    assert_eq!(receive.try_recv().unwrap().name, "year/2026.csv", "the object that filled the limit is still returned");
    assert!(receive.try_recv().is_err(), "the walk leaves before the next listed name once the limit is reached");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_on_a_drive_in_the_current_format_skips_the_leftover_old_metadata_name() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("report.csv");
    std::fs::write(directory.0.join(BUCKET).join(crate::XL_STORAGE_FORMAT_FILE_V1), br#"{"version":"1.0.1","format":"xl"}"#).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("only the stored object is listed") };
    assert_eq!(entry.name, "report.csv", "the old name of an unmigrated object is not an object on a drive that is not legacy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_drive_that_cannot_read_the_old_metadata_keeps_the_name_as_a_folder() {
    let (directory, drive) = LocalDirectory::drive_with_distribution("CRCMOD");
    let bucket = directory.0.join(BUCKET);
    // An unmigrated object whose old metadata could not be read: the name stays a folder of the listing.
    std::fs::create_dir_all(bucket.join("old.csv").join(crate::XL_STORAGE_FORMAT_FILE_V1)).unwrap();

    let entries = listing(&drive, WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() }).await;

    let [entry] = entries.as_slice() else { panic!("the unreadable name is kept as a folder") };
    assert_eq!(entry.name, "old.csv/");
    assert!(entry.metadata.is_empty(), "a folder carries no metadata");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_folder_whose_scan_the_client_canceled_ends_the_walk() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("year/2026.csv");
    let volume = directory.0.join(BUCKET).into_os_string().into_string().unwrap();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let ctx = Ctx::background();
    let (send, mut receive) = tokio::sync::mpsc::channel(1);
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);

    let mut visit = std::pin::pin!(walker.visit_directory_logging_scan_error("year/".to_string()));
    let wait_for_the_folder = std::future::poll_fn(|task| {
        assert!(visit.as_mut().poll(task).is_pending(), "the object inside the folder has nowhere to go");
        if receive.is_empty() { std::task::Poll::Pending } else { std::task::Poll::Ready(()) }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), wait_for_the_folder).await.unwrap();
    ctx.cancel();

    let error = visit.await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error), "the canceled scan of a folder ends the walk instead of being logged away: {error:#}");
    assert_eq!(receive.try_recv().unwrap().name, "year/", "the folder itself reached the caller before its scan was canceled");
    assert!(receive.try_recv().is_err(), "the object inside the folder never reaches the caller");
}

#[tokio::test]
async fn an_entry_cannot_be_handed_on_when_the_reader_of_the_walk_has_gone() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), ..Default::default() };
    let (mut walker, _out) = walk_state(&drive, &ctx, &options);

    let error = walker.send(MetaCacheEntry { name: "year/2025/report.csv".into(), ..Default::default() }).await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the walk names the closed stream instead of waiting for a reader that is gone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_listing_limit_cuts_each_drive_only_when_the_caller_asks_for_it() {
    async fn listed(set: &Arc<ErasureObjects>, stop_disk_at_limit: bool) -> Vec<String> {
        let options = ListPathOptions {
            bucket: BUCKET.into(),
            base_dir: "2025/".into(),
            ask_disks: "auto".into(),
            recursive: true,
            versioned: true,
            limit: 2,
            stop_disk_at_limit,
            ..Default::default()
        };
        let (sender, mut receiver) = tokio::sync::mpsc::channel(32);
        let status = set.list_path(&Ctx::background(), options, &sender).await;
        assert!(status.as_ref().is_ok() || status.as_ref().is_err_and(|error| s3lite_errkit::is_stream_end(error)), "{status:?}");
        drop(sender);
        let mut names = Vec::new();
        while let Some(entry) = receiver.recv().await {
            names.push(entry.name);
        }
        names
    }

    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for _ in 0..4 {
        let (directory, disk) = LocalDirectory::online_drive();
        for entry in 0..10 {
            directory.write_object(&format!("2025/report{entry:02}.csv"));
        }
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = Arc::new(erasure_set(disks));

    let uncapped = listed(&set, false).await;
    assert_eq!(uncapped.len(), 10, "without stop_disk_at_limit every drive lists all it holds and the caller cuts the list: {uncapped:?}");
    let capped = listed(&set, true).await;
    assert_eq!(capped.len(), 6, "with stop_disk_at_limit each drive stops after the limit plus the over-read the resolver needs: {capped:?}");
    assert!(capped.iter().all(|name| uncapped.contains(name)), "the capped listing is a subset of the uncapped one: {capped:?}");
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_walk_refuses_a_volume_name_that_names_no_volume() {
    let (_directory, drive) = LocalDirectory::drive();
    for name in ["", ".", ".."] {
        let options = WalkDirOptions { bucket: name.into(), ..Default::default() };
        let error = xl_storage_walk_dir(&drive, &Ctx::background(), options, Box::new(tokio::io::sink())).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound), "{name:?} is not a volume and must be refused before any access check");
    }
}

#[tokio::test]
async fn a_queued_folder_that_cannot_be_handed_on_ends_the_name_that_finished_it() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let (send, receive) = tokio::sync::mpsc::channel(1);
    drop(receive);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    let listing = DirectoryListing::new("", String::new());
    let mut stack = vec!["a/".to_string()];

    let error = walker.process_entry(&listing, &mut stack, "zebra.csv").await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the folder queued before the listed name never reached the reader");
    assert_eq!(stack, ["a/"], "a folder whose hand-off failed is not marked finished");
}

#[tokio::test]
async fn the_last_queued_folder_that_cannot_be_handed_on_ends_the_walk() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let (send, receive) = tokio::sync::mpsc::channel(1);
    drop(receive);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    let mut stack = vec!["year/".to_string()];

    let error = walker.flush_directories(&mut stack).await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the folder left on the stack never reached the reader");
    assert_eq!(stack, ["year/"], "the folder stays queued: the walk did not finish it");
}
