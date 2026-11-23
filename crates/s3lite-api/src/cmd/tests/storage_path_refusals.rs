//! The metadata calls, the directory walk and the scan of a guarded storage: a payload that names a path outside the volume,
//! or erasure parameters that cannot size a shard, is refused before the drive is asked.
use super::server::TestServer;
use crate::cmd::bucket;
use crate::cmd::storage_rest_server_guard::GuardedStorage;
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, StorageAPI, VersionLoc};
use s3lite_services::cmd::{ErasureObjectsErasureMultipart4, target};
use s3lite_types::cmd::{DeleteOptions, FileInfo, FileInfoVersions, ObjectPartInfo, RenameOptions, UpdateMetadataOpts};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_xl_storage::cmd::rename;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_ports::ports::storage::{RenameMove, StoragePath};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;

const VOLUME: &str = "refusevol";
const BAD: &str = "../outside";

async fn guarded(tag: &str) -> (TestServer, GuardedStorage) {
    let server = TestServer::start(tag).await;
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
    let storage = GuardedStorage { storage_api: drive, meta: MetaPrefix::default() };
    storage.make_vol(&Ctx::background(), VOLUME.to_string()).await.expect("volume");
    (server, storage)
}

fn refused_as(result: Result<()>, expected: &StorageError) -> bool {
    matches!(result, Err(error) if s3lite_errkit::has(&error, expected))
}

fn path(name: &str) -> StoragePath {
    StoragePath::new(VOLUME, name)
}

fn with_data_dir(data_dir: &str) -> FileInfo {
    FileInfo { data_dir: data_dir.to_string(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_metadata_payload_that_leaves_the_volume_is_refused() {
    let (_server, storage) = guarded("refuse-metadata").await;
    let ctx = Ctx::background();
    let denied = StorageError::FileAccessDenied;
    for (target, data_dir) in [(BAD, ""), ("object", BAD)] {
        let delete = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() };
        assert!(refused_as(storage.delete_version(&ctx, path(target), with_data_dir(data_dir), delete).await, &denied), "{target} {data_dir}");
        assert!(refused_as(storage.write_metadata(&ctx, String::new(), path(target), with_data_dir(data_dir)).await, &denied), "{target} {data_dir}");
        assert!(refused_as(storage.update_metadata(&ctx, path(target), with_data_dir(data_dir), UpdateMetadataOpts::default()).await, &denied), "{target} {data_dir}");
    }
    let old_data_dir = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { old_data_dir: BAD.to_string(), ..Default::default() } };
    assert!(refused_as(storage.delete_version(&ctx, path("object"), FileInfo::default(), old_data_dir).await, &denied));
    assert!(refused_as(storage.read_version(&ctx, VersionLoc { path: path(BAD), ..Default::default() }, ReadOptions::default()).await.map(|_| ()), &denied));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_of_versions_with_a_path_outside_the_volume_is_refused_whole() {
    let (_server, storage) = guarded("refuse-versions").await;
    let versions = vec![FileInfoVersions { name: "fine".to_string(), ..Default::default() }, FileInfoVersions { name: BAD.to_string(), ..Default::default() }];
    let errors = storage.delete_versions(&Ctx::background(), VOLUME.to_string(), versions, DeleteOptions::default()).await;
    assert_eq!(errors.len(), 2);
    for error in errors {
        assert!(refused_as(Err(error.expect("every version of the batch is refused")), &StorageError::FileAccessDenied));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rename_of_data_names_no_path_outside_the_volume_and_no_volume_root() {
    let (_server, storage) = guarded("refuse-rename-data").await;
    let ctx = Ctx::background();
    let denied = StorageError::FileAccessDenied;
    for (source, destination, data_dir) in [(BAD, "fine", ""), ("fine", "", ""), ("fine", "fine2", BAD)] {
        let rename = RenameMove { src: path(source), dst: path(destination) };
        let result = storage.rename_data(&ctx, rename, with_data_dir(data_dir), RenameOptions::default()).await;
        assert!(refused_as(result.map(|_| ()), &denied), "{source} {destination} {data_dir}");
    }
}

fn part_of_size(size: i64) -> FileInfo {
    FileInfo { parts: vec![ObjectPartInfo { size, ..Default::default() }], ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn parts_that_cannot_be_sized_are_refused_before_a_check_or_a_verify() {
    let (_server, storage) = guarded("refuse-erasure").await;
    let ctx = Ctx::background();
    let corrupt = StorageError::FileCorrupt;
    let checked = storage.check_parts(&ctx, VOLUME.to_string(), "object".to_string(), part_of_size(10)).await;
    assert!(refused_as(checked.map(|_| ()), &corrupt));
    let verified = storage.verify_file(&ctx, VOLUME.to_string(), "object".to_string(), part_of_size(10)).await;
    assert!(refused_as(verified.map(|_| ()), &corrupt));
    let bad_data_dir = storage.check_parts(&ctx, VOLUME.to_string(), "object".to_string(), with_data_dir(BAD)).await;
    assert!(refused_as(bad_data_dir.map(|_| ()), &StorageError::FileAccessDenied));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_is_not_renamed_under_a_parent_outside_the_volume() {
    let (_server, storage) = guarded("refuse-part-parent").await;
    let rename = RenameMove { src: path("fine"), dst: path("fine2") };
    let result = storage.rename_part(&Ctx::background(), rename, Vec::new(), BAD.to_string()).await;
    assert!(refused_as(result, &StorageError::FileAccessDenied));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_and_a_scan_of_a_path_outside_the_volume_are_refused() {
    let (_server, storage) = guarded("refuse-walk").await;
    let ctx = Ctx::background();
    let denied = StorageError::FileAccessDenied;
    let mut sink = tokio::io::sink();
    for (bucket, base_dir) in [(BAD, ""), (VOLUME, BAD)] {
        let options = WalkDirOptions { bucket: bucket.to_string(), base_dir: base_dir.to_string(), ..Default::default() };
        assert!(refused_as(storage.walk_dir(&ctx, options, &mut sink).await, &denied), "{bucket} {base_dir}");
    }
    let (updates, mut updated) = tokio::sync::mpsc::channel(1);
    let mut cache = DataUsageCache::default();
    cache.info.name = BAD.to_string();
    let options = NSScannerOpts { updates: Some(updates), scan_mode: s3lite_admin_types::HealScanMode(0), should_sleep: Box::new(|| false) };
    assert!(refused_as(storage.ns_scanner(&ctx, cache, options).await.map(|_| ()), &denied));
    assert!(updated.recv().await.is_none(), "the scan closed its update channel before it refused");
}
