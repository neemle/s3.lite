//! The drives of a node as a peer uses them: the storage client of the product over the grid and HTTP of the node reads and
//! writes volumes, files and object metadata, lists and walks directories and scans a drive.
use super::internode_rig::Rig;
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{DeleteVersionOpts, NSScannerOpts, StorageAPI, VersionLoc};
use s3lite_rpc_client::cmd::storage_rest_client::StorageRESTClient;
use s3lite_services::cmd::{
    BucketConfigUpdates, ErasureObjectsErasureMultipart4, ObjectIO, RemoteTargetAdministration,
    ReplicationStatsUpdates,
};
use s3lite_types::cmd::{DeleteOptions, DiskInfoOptions, FileInfoVersions, RenameOptions, UpdateMetadataOpts};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::xl_consts::ReadOptions;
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
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StoragePath};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;

const BUCKET: &str = "peerbucket";
const OBJECT: &str = "dir/object.txt";

fn path(name: &str) -> StoragePath {
    StoragePath::new(BUCKET, name)
}

async fn with_object(tag: &str) -> (Rig, StorageRESTClient) {
    let rig = Rig::start(tag).await;
    rig.node.make_bucket(BUCKET).await;
    rig.node.put_object(BUCKET, OBJECT, b"object data").await;
    let client = rig.drive_client(0);
    (rig, client)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_reads_the_volumes_and_files_of_a_drive() {
    let (_rig, drive) = with_object("drives-files").await;
    let ctx = Ctx::background();
    assert!(drive.disk_info(&ctx, DiskInfoOptions::default()).await.expect("disk info").total > 0);
    assert_eq!(drive.stat_vol(&ctx, BUCKET.to_string()).await.expect("stat").name, BUCKET);
    let mut listed = drive.list_dir(&ctx, String::new(), path("dir"), -1).await.expect("list");
    listed.sort();
    assert_eq!(listed, ["object.txt/"]);

    drive.write_all(&ctx, BUCKET.to_string(), "plain/a.txt".to_string(), b"alpha".to_vec()).await.expect("write");
    assert_eq!(drive.read_all(&ctx, BUCKET.to_string(), "plain/a.txt".to_string()).await.expect("read"), b"alpha");
    drive.append_file(&ctx, BUCKET.to_string(), "plain/a.txt".to_string(), b"-beta".to_vec()).await.expect("append");
    let mut source: &[u8] = b"gamma";
    drive.create_file(&ctx, String::new(), path("plain/b.txt"), FileSource { size: 5, reader: &mut source }).await.expect("create");
    let mut buffer = [0u8; 10];
    let read = drive.read_file(&ctx, path("plain/a.txt"), FileSlice { offset: 0, buf: &mut buffer }, None).await.expect("read file");
    assert_eq!((read, &buffer), (10, b"alpha-beta"));
    let mut stream = drive.read_file_stream(&ctx, path("plain/b.txt"), 1, 3).await.expect("stream");
    let mut streamed = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut streamed).await.expect("streamed bytes");
    assert_eq!(streamed, b"amm");
    let stats = drive.stat_info_file(&ctx, BUCKET.to_string(), "plain/a.txt".to_string(), false).await.expect("stat info");
    assert_eq!(stats[0].size, 10);

    drive.rename_file(&ctx, RenameMove { src: path("plain/a.txt"), dst: path("plain/c.txt") }).await.expect("rename");
    drive.delete(&ctx, BUCKET.to_string(), "plain/c.txt".to_string(), DeleteOptions::default()).await.expect("delete");
    drive.delete_bulk(&ctx, BUCKET.to_string(), vec!["plain/b.txt".to_string()]).await.expect("bulk delete");
    assert!(drive.read_all(&ctx, BUCKET.to_string(), "plain/b.txt".to_string()).await.is_err());
    let refused = drive.read_all(&ctx, BUCKET.to_string(), "../outside".to_string()).await.expect_err("a path outside the volume");
    assert!(refused.to_string().contains(&StorageError::FileAccessDenied.to_string()), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_reads_and_changes_the_metadata_of_an_object() {
    let (_rig, drive) = with_object("drives-metadata").await;
    let ctx = Ctx::background();
    let location = VersionLoc { path: path(OBJECT), ..Default::default() };
    let info = drive.read_version(&ctx, location.clone(), ReadOptions::default()).await.expect("read version");
    assert_eq!((info.name.as_str(), info.size), (OBJECT, 11));
    assert!(drive.read_xl(&ctx, BUCKET.to_string(), OBJECT.to_string(), false).await.expect("read xl").buf.is_some());
    let checked = drive.check_parts(&ctx, BUCKET.to_string(), OBJECT.to_string(), info.clone()).await.expect("check parts");
    assert!(!checked.results.is_empty());
    let verified = drive.verify_file(&ctx, BUCKET.to_string(), OBJECT.to_string(), info.clone()).await.expect("verify");
    assert!(!verified.results.is_empty());
    let part_paths = vec![format!("{OBJECT}/part.1.meta")];
    drive.read_parts(&ctx, BUCKET.to_string(), part_paths).await.expect("read parts");
    drive.clean_abandoned_data(&ctx, BUCKET.to_string(), OBJECT.to_string()).await.expect("clean");

    drive.write_metadata(&ctx, String::new(), path("copy/object.txt"), info.clone()).await.expect("write metadata");
    let mut changed = info.clone();
    changed.metadata.insert("x-test".to_string(), "changed".to_string());
    drive.update_metadata(&ctx, path("copy/object.txt"), changed, UpdateMetadataOpts::default()).await.expect("update metadata");
    let copy = drive.read_version(&ctx, VersionLoc { path: path("copy/object.txt"), ..Default::default() }, ReadOptions::default()).await.expect("the copy");
    assert_eq!(copy.metadata.get("x-test").map(String::as_str), Some("changed"));
    drive.delete_version(&ctx, path("copy/object.txt"), copy, DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await.expect("delete version");
    let versions = vec![FileInfoVersions { volume: BUCKET.to_string(), name: OBJECT.to_string(), versions: vec![info], ..Default::default() }];
    let errors = drive.delete_versions(&ctx, BUCKET.to_string(), versions, DeleteOptions::default()).await;
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert!(drive.read_version(&ctx, location, ReadOptions::default()).await.is_err(), "the object is gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_renames_the_data_of_an_object_and_gets_the_refusal_of_a_missing_source() {
    let (_rig, drive) = with_object("drives-rename").await;
    let ctx = Ctx::background();
    let info = drive.read_version(&ctx, VersionLoc { path: path(OBJECT), ..Default::default() }, ReadOptions::default()).await.expect("read version");
    let missing = RenameMove { src: StoragePath::new(BUCKET, "nothing/here"), dst: path("dir/other.txt") };
    let refused = drive.rename_data(&ctx, missing.clone(), info, RenameOptions::default()).await.expect_err("a source that is not there");
    assert!(!refused.to_string().is_empty());
    let inline = drive.read_version(&ctx, VersionLoc { path: path(OBJECT), ..Default::default() }, ReadOptions { read_data: true, ..Default::default() }).await.expect("the version with its inline data");
    drive.rename_data(&ctx, missing, inline, RenameOptions::default()).await.expect("an inline object brings its data with the call, no source is needed");
    let moved = drive.read_version(&ctx, VersionLoc { path: path("dir/other.txt"), ..Default::default() }, ReadOptions::default()).await.expect("the inline object under its new name");
    assert_eq!(moved.size, 11);
    let moved = drive.rename_part(&ctx, RenameMove { src: StoragePath::new(BUCKET, "nothing/part.1"), dst: path("dir/part.1") }, Vec::new(), String::new()).await;
    assert!(moved.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_walks_and_scans_a_drive() {
    let (_rig, drive) = with_object("drives-walk").await;
    let ctx = Ctx::background();
    let (writer, mut reader) = tokio::io::duplex(1 << 20);
    drive.walk_dir(&ctx, WalkDirOptions { bucket: BUCKET.to_string(), recursive: true, ..Default::default() }, Box::new(writer)).await.expect("walk");
    let mut walked = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut walked).await.expect("the walk");
    assert!(!walked.is_empty(), "the object is listed");
    let mut cache = DataUsageCache::default();
    cache.info.name = BUCKET.to_string();
    let options = NSScannerOpts { updates: None, scan_mode: crate::admin_types::HealScanMode(0), should_sleep: Box::new(|| false) };
    let scanned = drive.ns_scanner(&ctx, cache, options).await;
    let usage = scanned.expect("the scan");
    assert_eq!(usage.info.name, BUCKET);
}
