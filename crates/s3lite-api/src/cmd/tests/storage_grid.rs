//! The grid half of the storage REST server of a drive: every call answers DiskNotFound for a disk-id that is not the drive's,
//! and does its work on the drive when the id is right.
use super::server::TestServer;
use crate::cmd::node;
use crate::cmd::storage_rest_server::StorageRESTServer;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_rpc_proto::cmd::{
    NsScannerOptions, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_HEALING, STORAGE_REST_INCL_FREE_VERSIONS,
    STORAGE_REST_VOLUME,
};
use s3lite_services::cmd::{BucketMetadataStore, NotificationRules, ObjectIO, RemoteTargetAdministration};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, DeleteFileHandlerParams, DeleteOptions, DeleteVersionHandlerParams,
    DiskInfoOptions, MetadataHandlerParams, ReadAllHandlerParams, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameFileHandlerParams, RenamePartHandlerParams,
    WriteAllHandlerParams,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::usage_cache::DataUsageCache;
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
use crate::internal::grid;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;

const BUCKET: &str = "gridbkt";
const OBJECT: &str = "dir/o.txt";
const STALE: &str = "not-the-disk";

struct Drive {
    server: StorageRESTServer,
    disk_id: String,
    _node: TestServer,
}

async fn drive(tag: &str) -> Drive {
    let node = TestServer::start(tag).await;
    node.make_bucket(BUCKET).await;
    node.put_object(BUCKET, OBJECT, b"object data").await;
    let storage = node.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
    let server = StorageRESTServer { endpoint: storage.endpoint(), drives: node.app.infra.drives.clone(), meta: node.app.cells.rt.meta_prefix(), app: node.app };
    Drive { disk_id: storage.get_disk_id().unwrap_or_default(), server, _node: node }
}

fn message(error: Option<grid::RemoteErr>) -> String {
    error.map(|error| error.0).unwrap_or_default()
}

fn mss(disk_id: &str, pairs: &[(&str, &str)]) -> Box<grid::MSS> {
    let mut parameters = grid::new_mss();
    parameters.set(STORAGE_REST_DISK_ID, disk_id);
    for (key, value) in pairs {
        parameters.set(key, value);
    }
    Box::new(parameters)
}

fn disk_not_found() -> String {
    StorageError::DiskNotFound.to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_for_another_disk_is_answered_disk_not_found() {
    let drive = drive("grid-stale").await;
    let server = &drive.server;
    let ctx = Ctx::background();
    let (sink, _receiver) = mpsc::channel(8);
    assert_eq!(message(server.disk_info_handler(Box::new(DiskInfoOptions { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.stat_vol_handler(mss(STALE, &[])).await.1), disk_not_found());
    assert_eq!(message(server.read_version_handler_ws(mss(STALE, &[])).await.1), disk_not_found());
    assert_eq!(message(server.read_xl_handler_ws(mss(STALE, &[])).await.1), disk_not_found());
    assert_eq!(message(server.list_dir_handler(ctx.clone(), mss(STALE, &[]), mpsc::channel(1).0).await), disk_not_found());
    assert_eq!(message(server.write_all_handler(Box::new(WriteAllHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.read_all_handler(Box::new(ReadAllHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.delete_file_handler(Box::new(DeleteFileHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.delete_version_handler(Box::new(DeleteVersionHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.write_metadata_handler(Box::new(MetadataHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.update_metadata_handler(Box::new(MetadataHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.rename_file_handler(Box::new(RenameFileHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    assert_eq!(message(server.rename_part_handler(Box::new(RenamePartHandlerParams { disk_id: STALE.to_string(), ..Default::default() })).await.1), disk_not_found());
    let rename = RenameDataHandlerParams { disk_id: STALE.to_string(), ..Default::default() };
    assert_eq!(message(server.rename_data_handler(&rename).await.1), disk_not_found());
    let inline = Box::new(RenameDataInlineHandlerParams { rename_data_handler_params: rename, ..Default::default() });
    assert_eq!(message(server.rename_data_inline_handler(inline).await.1), disk_not_found());
    let check = Box::new(CheckPartsHandlerParams { disk_id: STALE.to_string(), ..Default::default() });
    assert_eq!(message(server.check_parts_handler(ctx.clone(), check, mpsc::channel(1).0).await), disk_not_found());
    let scan = Box::new(NsScannerOptions { disk_id: STALE.to_string(), ..Default::default() });
    assert_eq!(message(server.ns_scanner_handler(ctx, scan, mpsc::channel(1).0).await), disk_not_found());
    let walk = WalkDirOptions { disk_id: STALE.to_string(), ..Default::default() };
    let (out, _walked) = mpsc::channel(8);
    assert_eq!(message(server.walk_dir_handler(Ctx::background(), walk.marshal_msg(Vec::new()).unwrap(), out).await), disk_not_found());
    assert_eq!(message(server.walk_dir_handler(Ctx::background(), b"not msgp".to_vec(), sink.clone()).await).is_empty(), false, "a payload that is not msgp is refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn files_and_volumes_of_the_drive_are_served_over_the_grid() {
    let drive = drive("grid-files").await;
    let (server, id) = (&drive.server, drive.disk_id.as_str());
    let volume = server.stat_vol_handler(mss(id, &[(STORAGE_REST_VOLUME, BUCKET)])).await;
    assert_eq!(volume.0.unwrap().name, BUCKET);
    assert!(!message(server.stat_vol_handler(mss(id, &[(STORAGE_REST_VOLUME, "no-such-volume")])).await.1).is_empty());
    let info = server.disk_info_handler(Box::new(DiskInfoOptions { disk_id: id.to_string(), ..Default::default() })).await;
    assert!(info.1.is_none() && info.0.unwrap().total > 0);

    let write = WriteAllHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: "g/file.txt".to_string(), buf: b"grid bytes".to_vec() };
    assert!(server.write_all_handler(Box::new(write)).await.1.is_none());
    let read = ReadAllHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: "g/file.txt".to_string() };
    let (bytes, error) = server.read_all_handler(Box::new(read.clone())).await;
    assert!(error.is_none());
    assert_eq!(bytes.unwrap().0.as_deref(), Some(b"grid bytes".as_slice()));
    let (_, error) = server.read_all_handler(Box::new(ReadAllHandlerParams { file_path: "g/none.txt".to_string(), ..read })).await;
    assert!(!message(error).is_empty());

    let (out, mut listed) = mpsc::channel(4);
    let names = mss(id, &[(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_DIR_PATH, "g"), (STORAGE_REST_COUNT, "-1")]);
    assert!(server.list_dir_handler(Ctx::background(), names, out).await.is_none());
    assert_eq!(listed.recv().await.unwrap().entries, ["file.txt"]);
    let bad_count = mss(id, &[(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_DIR_PATH, "g"), (STORAGE_REST_COUNT, "many")]);
    assert!(!message(server.list_dir_handler(Ctx::background(), bad_count, mpsc::channel(1).0).await).is_empty());
    let missing_dir = mss(id, &[(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_DIR_PATH, "none"), (STORAGE_REST_COUNT, "-1")]);
    assert!(!message(server.list_dir_handler(Ctx::background(), missing_dir, mpsc::channel(1).0).await).is_empty());

    let rename = RenameFileHandlerParams { disk_id: id.to_string(), src_volume: BUCKET.to_string(), src_file_path: "g/file.txt".to_string(), dst_volume: BUCKET.to_string(), dst_file_path: "g/moved.txt".to_string() };
    assert!(server.rename_file_handler(Box::new(rename)).await.1.is_none());
    let delete = DeleteFileHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: "g/moved.txt".to_string(), opts: DeleteOptions::default() };
    assert!(server.delete_file_handler(Box::new(delete)).await.1.is_none());
    let rename_part = RenamePartHandlerParams { disk_id: id.to_string(), src_volume: BUCKET.to_string(), src_file_path: "g/none".to_string(), dst_volume: BUCKET.to_string(), dst_file_path: "g/other".to_string(), ..Default::default() };
    assert!(!message(server.rename_part_handler(Box::new(rename_part)).await.1).is_empty(), "a part that does not exist");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_an_object_is_read_written_checked_and_deleted_over_the_grid() {
    let drive = drive("grid-meta").await;
    let (server, id) = (&drive.server, drive.disk_id.as_str());
    let at = [(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_FILE_PATH, OBJECT)];
    let (raw, error) = server.read_xl_handler_ws(mss(id, &at)).await;
    assert!(error.is_none() && raw.unwrap().buf.is_some_and(|buf| !buf.is_empty()));
    let mut with_flag = at.to_vec();
    with_flag.push((STORAGE_REST_HEALING, "false"));
    with_flag.push((STORAGE_REST_INCL_FREE_VERSIONS, "false"));
    let (info, error) = server.read_version_handler_ws(mss(id, &with_flag)).await;
    assert!(error.is_none());
    let info = *info.unwrap();
    assert_eq!((info.name.as_str(), info.size), (OBJECT, 11));
    let mut bad_flag = at.to_vec();
    bad_flag.push((STORAGE_REST_HEALING, "perhaps"));
    assert!(!message(server.read_version_handler_ws(mss(id, &bad_flag)).await.1).is_empty());
    let mut bad_free = at.to_vec();
    bad_free.push((STORAGE_REST_HEALING, "false"));
    bad_free.push((STORAGE_REST_INCL_FREE_VERSIONS, "perhaps"));
    assert!(!message(server.read_version_handler_ws(mss(id, &bad_free)).await.1).is_empty());

    let params = MetadataHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: OBJECT.to_string(), fi: info.clone(), ..Default::default() };
    assert!(server.write_metadata_handler(Box::new(params.clone())).await.1.is_none());
    assert!(server.update_metadata_handler(Box::new(params)).await.1.is_none());

    let (out, mut checked) = mpsc::channel(4);
    let check = CheckPartsHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: OBJECT.to_string(), fi: info.clone() };
    assert!(server.check_parts_handler(Ctx::background(), Box::new(check), out).await.is_none());
    assert!(checked.recv().await.is_some());
    let broken = CheckPartsHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: "../out".to_string(), fi: info.clone() };
    assert!(!message(server.check_parts_handler(Ctx::background(), Box::new(broken), mpsc::channel(1).0).await).is_empty());

    let rename = RenameDataHandlerParams { disk_id: id.to_string(), src_volume: BUCKET.to_string(), src_path: "none".to_string(), dst_volume: BUCKET.to_string(), dst_path: "other".to_string(), fi: info.clone(), ..Default::default() };
    assert!(!message(server.rename_data_handler(&rename).await.1).is_empty(), "a source that does not exist");

    let delete = DeleteVersionHandlerParams { disk_id: id.to_string(), volume: BUCKET.to_string(), file_path: OBJECT.to_string(), fi: info, ..Default::default() };
    assert!(server.delete_version_handler(Box::new(delete)).await.1.is_none());
    assert!(!message(server.read_xl_handler_ws(mss(id, &at)).await.1).is_empty(), "the object is gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_directory_is_walked_and_a_namespace_is_scanned_over_the_grid() {
    let drive = drive("grid-walk").await;
    let (server, id) = (&drive.server, drive.disk_id.clone());
    let walk = WalkDirOptions { disk_id: id.clone(), bucket: BUCKET.to_string(), recursive: true, ..Default::default() };
    let (out, mut walked) = mpsc::channel(64);
    assert!(server.walk_dir_handler(Ctx::background(), walk.marshal_msg(Vec::new()).unwrap(), out).await.is_none());
    assert!(walked.recv().await.is_some(), "the walk sends its entries");

    let (out, mut scans) = mpsc::channel(64);
    let mut cache = DataUsageCache::default();
    cache.info.name = BUCKET.to_string();
    let scan = Box::new(NsScannerOptions { disk_id: id.clone(), scan_mode: 1, cache: Some(Box::new(cache)) });
    let answer = server.ns_scanner_handler(Ctx::background(), scan, out).await;
    assert!(answer.is_none(), "{}", message(answer));
    let mut last = None;
    while let Some(response) = scans.recv().await {
        last = Some(response);
    }
    assert!(last.unwrap().final_.is_some(), "the last answer carries the whole cache");

    let without_cache = Box::new(NsScannerOptions { disk_id: id, scan_mode: 1, cache: None });
    assert_eq!(message(server.ns_scanner_handler(Ctx::background(), without_cache, mpsc::channel(1).0).await), "NSScannerHandler: provided cache is nil");
}
