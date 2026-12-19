//! The calls that are not ported yet are answered by the storage behind, as the old drive answers them.

use super::{Pair, told};
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StorageAPI, StoragePath, VersionLoc,
};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, FileInfo, FileInfoVersions, RenameOptions, UpdateMetadataOpts};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::reloc::xl_consts::ReadOptions;

fn here(path: &str) -> StoragePath {
    StoragePath::new("bucket", path)
}

fn moving() -> RenameMove {
    RenameMove { src: here("one"), dst: here("two") }
}

/// What each call says, in one line per call: the old drive's and the new one's are the same.
async fn answers(pair: &Pair, old: bool) -> Vec<String> {
    let ctx = &pair.ctx;
    let storage: &dyn StorageAPI = if old { &*pair.old } else { &pair.new };
    let mut told_by = Vec::new();
    told_by.push(told(&storage.make_vol(ctx, "bucket".to_string()).await));
    told_by.push(told(&storage.disk_info(ctx, DiskInfoOptions::default()).await));
    let scan = NSScannerOpts {
        updates: None,
        scan_mode: Default::default(),
        should_sleep: Box::new(|| false),
    };
    told_by.push(told(&storage.ns_scanner(ctx, DataUsageCache::default(), scan).await));
    let mut sink = Vec::new();
    told_by.push(told(&storage.walk_dir(ctx, WalkDirOptions { bucket: "bucket".to_string(), ..Default::default() }, &mut sink).await));
    let del = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };
    told_by.push(told(&storage.delete_version(ctx, here("o"), FileInfo::default(), del).await));
    let versions = vec![FileInfoVersions::default()];
    told_by.push(format!("{}", storage.delete_versions(ctx, "bucket".to_string(), versions, DeleteOptions::default()).await.len()));
    told_by.push(told(&storage.delete_bulk(ctx, "bucket".to_string(), vec!["o".to_string()]).await));
    told_by.push(told(&storage.write_metadata(ctx, String::new(), here("o"), FileInfo::default()).await));
    told_by.push(told(&storage.update_metadata(ctx, here("o"), FileInfo::default(), UpdateMetadataOpts::default()).await));
    let loc = VersionLoc { path: here("o"), ..Default::default() };
    told_by.push(told(&storage.read_version(ctx, loc, ReadOptions::default()).await));
    told_by.push(told(&storage.read_xl(ctx, "bucket".to_string(), "o".to_string(), false).await));
    told_by.push(told(&storage.rename_data(ctx, moving(), FileInfo::default(), RenameOptions::default()).await));
    told_by.push(told(&storage.list_dir(ctx, String::new(), here(""), 0).await));
    let mut buffer = [0_u8; 4];
    told_by.push(told(&storage.read_file(ctx, here("o"), FileSlice { offset: 0, buf: &mut buffer }, None).await));
    told_by.push(told(&storage.append_file(ctx, "bucket".to_string(), "o".to_string(), b"x".to_vec()).await));
    let mut reader: &[u8] = b"data";
    told_by.push(told(&storage.create_file(ctx, String::new(), here("c"), FileSource { size: 4, reader: &mut reader }).await));
    told_by.push(told(&storage.read_file_stream(ctx, here("c"), 0, 4).await));
    told_by.push(told(&storage.rename_file(ctx, moving()).await));
    told_by.push(told(&storage.rename_part(ctx, moving(), Vec::new(), String::new()).await));
    told_by.push(told(&storage.check_parts(ctx, "bucket".to_string(), "o".to_string(), FileInfo::default()).await));
    told_by.push(told(&storage.delete(ctx, "bucket".to_string(), "o".to_string(), DeleteOptions::default()).await));
    told_by.push(told(&storage.verify_file(ctx, "bucket".to_string(), "o".to_string(), FileInfo::default()).await));
    told_by.push(told(&storage.stat_info_file(ctx, "bucket".to_string(), "o".to_string(), false).await));
    told_by.push(told(&storage.read_parts(ctx, "bucket".to_string(), vec!["o".to_string()]).await));
    told_by.push(told(&storage.clean_abandoned_data(ctx, "bucket".to_string(), "o".to_string()).await));
    told_by
}

#[tokio::test]
async fn the_calls_not_ported_yet_answer_as_the_old_drive_does() {
    let pair = Pair::new();
    let old = answers(&pair, true).await;
    let pair_new = Pair::new();
    let new = answers(&pair_new, false).await;
    assert_eq!(old, new);
}

#[tokio::test]
async fn what_describes_the_drive_is_that_of_the_storage_behind() {
    let pair = Pair::new();
    let (old, new): (&dyn StorageAPI, &dyn StorageAPI) = (&*pair.old, &pair.new);
    assert_eq!(old.is_local(), new.is_local());
    assert_eq!(old.is_online(), new.is_online());
    assert_eq!(old.get_disk_loc(), new.get_disk_loc());
    assert_eq!(old.waiting_calls(), new.waiting_calls());
    assert_eq!(old.hostname(), new.hostname());
    assert_eq!(told(&old.get_disk_id()), told(&new.get_disk_id()));
    assert_eq!(old.healing().is_some(), new.healing().is_some());
    assert_eq!(old.string().len() > 0, new.string().len() > 0);
    assert_eq!(old.endpoint().is_local, new.endpoint().is_local);
    new.set_disk_id("id");
    assert_eq!(told(&new.close()), told(&old.close()));
}
