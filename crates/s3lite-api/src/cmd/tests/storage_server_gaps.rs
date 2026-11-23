//! The storage server of a drive in the cases the calls of a healthy peer do not reach: a token of another user, a drive that is
//! gone, a scan that is refused, a rename of data that succeeds, the reader of a request body and the flags of a request.
use super::server::TestServer;
use crate::cmd::node;
use crate::cmd::storage_rest_server::{
    CloseNotifier, StorageRESTServer, strconv_parse_bool, validate_storage_request_token,
};
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{StorageAPI, VersionLoc};
use s3lite_rpc_client::cmd::peer_rest_client::rest;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_rpc_proto::cmd::{AuthTokenError, NsScannerOptions};
use s3lite_services::cmd::{ObjectIO, authenticate_node, done};
use s3lite_types::cmd::{DiskInfoOptions, RenameDataHandlerParams, endpoint};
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
use s3lite_ports::ports::storage::StoragePath;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use std::task::Poll;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const BUCKET: &str = "gapbucket";
const OBJECT: &str = "dir/object.txt";

fn server_of(node: &TestServer, drive_path: Option<&str>) -> StorageRESTServer {
    let drive = node.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
    let mut endpoint = drive.endpoint();
    if let Some(path) = drive_path {
        endpoint.url.path = path.to_string();
    }
    StorageRESTServer { endpoint, drives: node.app.infra.drives.clone(), meta: node.app.cells.rt.meta_prefix(), app: node.app }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_token_of_the_root_user_is_valid() {
    let node = TestServer::start("storage-gaps-token").await;
    validate_storage_request_token(&node.app.iam, &node.internode_token()).expect("the token of the root user");
    let intruder = authenticate_node("intruder", "rootsecretkey1234").expect("a token signed with the secret of the node");
    let refused = validate_storage_request_token(&node.app.iam, &intruder).expect_err("a token of another user");
    assert_eq!(refused.to_string(), AuthTokenError::Authentication.to_string());
    let forged = authenticate_node("rootaccesskey", "another-secret-123").expect("a token signed with another secret");
    assert!(validate_storage_request_token(&node.app.iam, &forged).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_not_there_has_no_storage_for_any_disk_id() {
    let node = TestServer::start("storage-gaps-absent").await;
    let absent = server_of(&node, Some("/nowhere"));
    assert!(absent.storage_with_id("").is_none());
    assert!(absent.storage_with_id("any-disk").is_none());
    let present = server_of(&node, None);
    assert!(present.storage_with_id("").is_some(), "a request without a disk id is allowed");
    assert!(present.storage_with_id("another-disk").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_be_read_reports_its_error_as_its_info() {
    let node = TestServer::start("storage-gaps-info").await;
    let server = server_of(&node, None);
    std::fs::remove_dir_all(&server.endpoint.url.path).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let (info, error) = server.disk_info_handler(Box::new(DiskInfoOptions::default())).await;
    assert!(error.is_none(), "the call itself worked");
    assert!(!info.expect("an info").error.is_empty(), "the info of a drive that is gone carries the reason");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_of_a_cache_outside_the_volumes_is_refused() {
    let node = TestServer::start("storage-gaps-scan").await;
    let server = server_of(&node, None);
    let mut cache = DataUsageCache::default();
    cache.info.name = "../outside".to_string();
    let options = NsScannerOptions { cache: Some(Box::new(cache)), ..Default::default() };
    let (out, _scanned) = mpsc::channel(4);
    let refused = server.ns_scanner_handler(Ctx::background(), Box::new(options), out).await;
    assert_eq!(refused.map(|error| error.0), Some(StorageError::FileAccessDenied.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_data_of_an_object_is_renamed_to_another_name() {
    let node = TestServer::start("storage-gaps-rename").await;
    node.make_bucket(BUCKET).await;
    node.put_object(BUCKET, OBJECT, b"object data").await;
    let server = server_of(&node, None);
    let drive = server.get_storage().expect("the drive");
    let info = drive.read_version(&Ctx::background(), VersionLoc { path: StoragePath::new(BUCKET, OBJECT), ..Default::default() }, ReadOptions { read_data: true, ..Default::default() }).await.expect("the version");
    let params = RenameDataHandlerParams { src_volume: BUCKET.to_string(), src_path: OBJECT.to_string(), dst_volume: BUCKET.to_string(), dst_path: "dir/moved.txt".to_string(), fi: info, ..Default::default() };
    let (response, error) = server.rename_data_handler(&params).await;
    assert!(error.is_none(), "{error:?}");
    assert!(response.is_some());
    let moved = drive.read_version(&Ctx::background(), VersionLoc { path: StoragePath::new(BUCKET, "dir/moved.txt"), ..Default::default() }, ReadOptions::default()).await.expect("the object under its new name");
    assert_eq!(moved.size, 11);
}

#[test]
fn the_flags_of_a_request_are_the_ones_go_reads() {
    for text in ["1", "t", "T", "TRUE", "true", "True"] {
        assert!(strconv_parse_bool(text).unwrap(), "{text}");
    }
    for text in ["0", "f", "F", "FALSE", "false", "False"] {
        assert!(!strconv_parse_bool(text).unwrap(), "{text}");
    }
    let refused = strconv_parse_bool("yes").expect_err("not a flag");
    assert_eq!(refused.to_string(), "strconv.ParseBool: parsing \"yes\": invalid syntax");
}

/// A reader that gives its bytes, then ends or fails.
struct Script {
    chunks: Vec<&'static [u8]>,
    failure: bool,
}

impl tokio::io::AsyncRead for Script {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        if self.chunks.is_empty() {
            return Poll::Ready(if self.failure { Err(std::io::Error::other("the client went away")) } else { Ok(()) });
        }
        let chunk = self.chunks.remove(0);
        buffer.put_slice(chunk);
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn the_reader_of_a_request_body_tells_when_it_has_been_read_to_its_end_or_failed() {
    let done = CancellationToken::new();
    let mut body = CloseNotifier { rc: Box::new(Script { chunks: vec![b"abc"], failure: false }), done: Some(done.clone()) };
    let mut first = [0u8; 3];
    body.read_exact(&mut first).await.unwrap();
    assert!(!done.is_cancelled(), "there is more to ask for");
    let mut rest = Vec::new();
    body.read_to_end(&mut rest).await.unwrap();
    assert!(done.is_cancelled(), "the end of the body");
    assert!(body.done.is_none());
    let mut again = Vec::new();
    body.read_to_end(&mut again).await.unwrap();
    assert_eq!(body.read(&mut []).await.unwrap(), 0, "a read of nothing is no end of the body");

    let failed_done = CancellationToken::new();
    let mut failing = CloseNotifier { rc: Box::new(Script { chunks: vec![], failure: true }), done: Some(failed_done.clone()) };
    assert!(failing.read_to_end(&mut Vec::new()).await.is_err());
    assert!(failed_done.is_cancelled(), "a failure ends the wait for the body as well");
    assert!(failing.read_to_end(&mut Vec::new()).await.is_err(), "the failure is reported again, the token is only fired once");

    let closed_done = CancellationToken::new();
    let mut closing = CloseNotifier { rc: Box::new(Script { chunks: vec![b"x"], failure: false }), done: Some(closed_done.clone()) };
    closing.close().unwrap();
    assert!(closed_done.is_cancelled());
    closing.close().unwrap();
}

#[tokio::test]
async fn a_reader_that_has_nothing_yet_does_not_end_the_wait() {
    struct Silent;
    impl tokio::io::AsyncRead for Silent {
        fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
            Poll::Pending
        }
    }
    let done = CancellationToken::new();
    let mut body = CloseNotifier { rc: Box::new(Silent), done: Some(done.clone()) };
    let mut buffer = [0u8; 4];
    let waited = tokio::time::timeout(std::time::Duration::from_millis(50), body.read(&mut buffer)).await;
    assert!(waited.is_err());
    assert!(!done.is_cancelled());
}
