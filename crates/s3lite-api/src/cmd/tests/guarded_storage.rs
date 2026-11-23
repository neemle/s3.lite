//! The storage an internode call gets: every path of the payload is checked before the drive sees it, and a clean call
//! reaches the drive of the node.
use super::server::TestServer;
use crate::cmd::storage_rest_server_guard::GuardedStorage;
use s3lite_config::internal::config::drive;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    BucketConfigUpdates, ErasureObjectsErasureMultipart4, RemoteTargetAdministration,
    ReplicationStatsUpdates,
};
use s3lite_types::cmd::{DeleteOptions, FileInfo};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Result;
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
use s3lite_ports::ports::storage::{FileSlice, FileSource, RenameMove, StoragePath};

const VOLUME: &str = "guardvol";

async fn guarded(tag: &str) -> (TestServer, GuardedStorage) {
    let server = TestServer::start(tag).await;
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
    let storage = GuardedStorage { storage_api: drive, meta: MetaPrefix::default() };
    storage.make_vol(&Ctx::background(), VOLUME.to_string()).await.expect("volume");
    (server, storage)
}

fn refused<T>(result: Result<T>) -> bool {
    matches!(result, Err(error) if s3lite_errkit::has(&error, &StorageError::FileAccessDenied))
}

fn path(name: &str) -> StoragePath {
    StoragePath::new(VOLUME, name)
}

#[tokio::test(flavor = "multi_thread")]
async fn files_written_through_the_guard_are_read_listed_renamed_and_deleted() {
    let (_server, storage) = guarded("guard-files").await;
    let ctx = Ctx::background();
    storage.write_all(&ctx, VOLUME.to_string(), "dir/a.txt".to_string(), b"alpha".to_vec()).await.unwrap();
    assert_eq!(storage.read_all(&ctx, VOLUME.to_string(), "dir/a.txt".to_string()).await.unwrap(), b"alpha");
    storage.append_file(&ctx, VOLUME.to_string(), "dir/b.txt".to_string(), b"be".to_vec()).await.unwrap();
    storage.append_file(&ctx, VOLUME.to_string(), "dir/b.txt".to_string(), b"ta".to_vec()).await.unwrap();
    let mut source: &[u8] = b"gam";
    storage.create_file(&ctx, String::new(), path("dir/c.txt"), FileSource { size: 3, reader: &mut source }).await.unwrap();

    let mut listed = storage.list_dir(&ctx, String::new(), path("dir"), -1).await.unwrap();
    listed.sort();
    assert_eq!(listed, ["a.txt", "b.txt", "c.txt"]);
    let stats = storage.stat_info_file(&ctx, VOLUME.to_string(), "dir/b.txt".to_string(), false).await.unwrap();
    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].size, 4);

    let mut buffer = [0u8; 4];
    let read = storage.read_file(&ctx, path("dir/b.txt"), FileSlice { offset: 0, buf: &mut buffer }, None).await.unwrap();
    assert_eq!((read, &buffer), (4, b"beta"));
    let mut stream = storage.read_file_stream(&ctx, path("dir/c.txt"), 1, 2).await.unwrap();
    let mut streamed = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut streamed).await.unwrap();
    assert_eq!(streamed, b"am");

    storage.rename_file(&ctx, RenameMove { src: path("dir/a.txt"), dst: path("dir/z.txt") }).await.unwrap();
    assert_eq!(storage.read_all(&ctx, VOLUME.to_string(), "dir/z.txt".to_string()).await.unwrap(), b"alpha");
    storage.delete(&ctx, VOLUME.to_string(), "dir/z.txt".to_string(), DeleteOptions::default()).await.unwrap();
    storage.delete_bulk(&ctx, VOLUME.to_string(), vec!["dir/b.txt".to_string(), "dir/c.txt".to_string()]).await.unwrap();
    assert!(storage.read_all(&ctx, VOLUME.to_string(), "dir/b.txt".to_string()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_that_leaves_the_volume_is_refused_by_every_call() {
    let (_server, storage) = guarded("guard-refused").await;
    let ctx = Ctx::background();
    let (volume, bad) = (VOLUME.to_string(), "../outside".to_string());
    assert!(refused(storage.read_all(&ctx, volume.clone(), bad.clone()).await));
    assert!(refused(storage.write_all(&ctx, volume.clone(), bad.clone(), Vec::new()).await));
    assert!(refused(storage.append_file(&ctx, volume.clone(), bad.clone(), Vec::new()).await));
    assert!(refused(storage.stat_info_file(&ctx, volume.clone(), bad.clone(), false).await));
    assert!(refused(storage.clean_abandoned_data(&ctx, volume.clone(), bad.clone()).await));
    assert!(refused(storage.delete(&ctx, volume.clone(), bad.clone(), DeleteOptions::default()).await));
    assert!(refused(storage.read_xl(&ctx, volume.clone(), bad.clone(), false).await));
    assert!(refused(storage.list_dir(&ctx, String::new(), path(&bad), -1).await));
    assert!(refused(storage.read_file_stream(&ctx, path(&bad), 0, 1).await.map(|_| ())));
    assert!(refused(storage.read_parts(&ctx, volume.clone(), vec![bad.clone()]).await));
    assert!(refused(storage.check_parts(&ctx, volume.clone(), bad.clone(), FileInfo::default()).await));
    assert!(refused(storage.verify_file(&ctx, volume.clone(), bad.clone(), FileInfo::default()).await));
    assert!(refused(storage.delete_bulk(&ctx, volume.clone(), vec!["fine".to_string(), bad.clone()]).await));
    let mut source: &[u8] = b"";
    assert!(refused(storage.create_file(&ctx, String::new(), path(&bad), FileSource { size: 0, reader: &mut source }).await));
    let mut buffer = [0u8; 1];
    assert!(refused(storage.read_file(&ctx, path(&bad), FileSlice { offset: 0, buf: &mut buffer }, None).await));
    let into_root = RenameMove { src: path("fine"), dst: path("") };
    assert!(refused(storage.rename_file(&ctx, into_root.clone()).await), "a destination that is the volume itself");
    assert!(refused(storage.rename_part(&ctx, RenameMove { src: path(&bad), dst: path("fine") }, Vec::new(), String::new()).await));
    assert!(refused(storage.rename_part(&ctx, into_root, Vec::new(), "../parent".to_string()).await));
}
