use crate::common::*;
use s3lite_types::cmd::StorageError as SE;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::healing_tracker::{HEALING_TRACKER_FILENAME, new_healing_tracker};
use s3lite_ports::ports::storage::{FileSource, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions};
use s3lite_xl_storage::cmd::{OsMetrics, new_xl_storage, new_xl_storage_disk_id_check};
use s3lite_xl_storage::host::{TraceBus, XlStorageHost};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::lifecycle::knobs::Knobs;
use crate::lifecycle::drive_disk::{fresh_dir, open_with, purgeable_entries};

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
