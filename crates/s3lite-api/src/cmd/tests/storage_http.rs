//! The HTTP half of the storage REST server of a drive: authentication, the disk-id check and every call, against a real
//! drive of the node.
use super::server::TestServer;
use crate::cmd::peer_rest_server::reply;
use crate::cmd::storage_rest_server::{StorageHttp, StorageRESTServer, storage_http_router};
use s3lite_config::internal::config::drive;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_rpc_client::cmd::storage_rest_client::{msgp_decode_bytes, msgp_marshal};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_rpc_proto::cmd::{
    STORAGE_REST_DISK_ID, STORAGE_REST_FILE_PATH, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS, STORAGE_REST_VOLUME,
};
use s3lite_services::cmd::{ObjectIO, PoolDecommissionControl};
use s3lite_types::cmd::{
    DeleteBulkReq, DeleteVersionsErrsResp, FileInfo, FileInfoVersions, RawFileInfo, ReadPartsReq,
    endpoint,
};
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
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
use axum::body::Body;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use tower::ServiceExt;

pub(super) struct StorageCalls {
    router: axum::Router,
    prefix: String,
    token: String,
    pub disk_id: String,
}

pub(super) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl StorageCalls {
    pub(super) fn of(server: &TestServer) -> StorageCalls {
        let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
        let endpoint = drive.endpoint();
        let key = path_join(&[STORAGE_REST_PREFIX, endpoint.path.as_str()]);
        let storage = StorageRESTServer { endpoint, drives: server.app.infra.drives.clone(), meta: server.app.cells.rt.meta_prefix(), app: server.app };
        let router = storage_http_router(StorageHttp { servers: HashMap::from([(key.clone(), Arc::new(storage))]) });
        StorageCalls { router, prefix: format!("{key}/{STORAGE_REST_VERSION}"), token: server.internode_token(), disk_id: drive.get_disk_id().unwrap_or_default() }
    }

    pub(super) async fn send(&self, method: &str, call: &str, query: &[(&str, &str)], body: Vec<u8>) -> Reply {
        self.send_with(method, call, query, body, (&self.token, &now_nanos())).await
    }

    pub(super) async fn send_with(&self, method: &str, call: &str, query: &[(&str, &str)], body: Vec<u8>, (token, peer_time): (&str, &str)) -> Reply {
        let query: Vec<String> = query.iter().map(|(key, value)| format!("{key}={}", percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC))).collect();
        let uri = format!("{}{call}?{}", self.prefix, query.join("&"));
        let request = http::Request::builder().method(method).uri(uri).header("authorization", format!("Bearer {token}")).header("x-minio-time", peer_time).header("content-length", body.len()).body(Body::from(body)).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        Reply { status: parts.status.as_u16(), body: axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec() }
    }

    /// The answer of a keep-alive call: its success flag and the payload or the error text.
    pub(super) fn keepalive(reply: &Reply) -> (bool, Vec<u8>) {
        let body: Vec<u8> = reply.body.iter().copied().skip_while(|byte| *byte == b' ').collect();
        (body.first() == Some(&0), body.get(1..).unwrap_or_default().to_vec())
    }
}

fn now_nanos() -> String {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_string()
}

const VOLUME: &str = "httpvol";

async fn started(tag: &str) -> (TestServer, StorageCalls) {
    let server = TestServer::start(tag).await;
    let calls = StorageCalls::of(&server);
    let health = calls.send("POST", STORAGE_REST_METHOD_HEALTH, &[], Vec::new()).await;
    assert_eq!(health.status, 200, "{}", health.text());
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().unwrap();
    drive.make_vol(&Ctx::background(), VOLUME.to_string()).await.unwrap();
    (server, calls)
}

async fn health_with(calls: &StorageCalls, token: &str, peer_time: &str) -> u16 {
    calls.send_with("POST", STORAGE_REST_METHOD_HEALTH, &[], Vec::new(), (token, peer_time)).await.status
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_authenticated_against_the_root_credentials_and_the_time() {
    let (_server, calls) = started("storage-auth").await;
    let now = now_nanos();
    assert_eq!(health_with(&calls, "", &now).await, 401, "no token");
    assert_eq!(health_with(&calls, "not.a.token", &now).await, 401, "bad token");
    assert_eq!(health_with(&calls, &calls.token, "yesterday").await, 401, "malformed time");
    let old = (Timestamp::now().unix_nanos() - 3600 * 1_000_000_000).to_string();
    assert_eq!(health_with(&calls, &calls.token, &old).await, 401, "skewed time");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_for_another_disk_is_refused_as_stale() {
    let (_server, calls) = started("storage-stale").await;
    let reply = calls.send("POST", STORAGE_REST_METHOD_HEALTH, &[(STORAGE_REST_DISK_ID, "another-disk")], Vec::new()).await;
    assert_eq!(reply.status, 412);
    let same = calls.send("POST", STORAGE_REST_METHOD_HEALTH, &[(STORAGE_REST_DISK_ID, calls.disk_id.as_str())], Vec::new()).await;
    assert_eq!(same.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_paths_and_methods_are_not_found() {
    let (server, calls) = started("storage-routes").await;
    assert_eq!(calls.send("POST", "/nothing", &[], Vec::new()).await.status, 404);
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 404, "health is a POST");
    let outside = StorageCalls { prefix: "/minio/storage/elsewhere/v63".to_string(), ..StorageCalls::of(&server) };
    assert_eq!(outside.send("POST", STORAGE_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 404, "a drive of another node");
}

#[tokio::test(flavor = "multi_thread")]
async fn files_are_appended_created_read_and_listed_over_http() {
    let (_server, calls) = started("storage-files").await;
    let file = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir/a.txt")];
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_APPEND_FILE, &file, b"hello ".to_vec()).await.status, 200);
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_APPEND_FILE, &file, b"world".to_vec()).await.status, 200);
    let range = |offset: &'static str, length: &'static str| [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir/a.txt"), (STORAGE_REST_OFFSET, offset), (STORAGE_REST_LENGTH, length)];
    let read = calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &range("0", "11"), Vec::new()).await;
    assert_eq!((read.status, read.body.as_slice()), (200, b"hello world".as_slice()));
    let stream = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &range("6", "5"), Vec::new()).await;
    assert_eq!((stream.status, stream.body.as_slice()), (200, b"world".as_slice()));

    let created = calls.send("POST", STORAGE_REST_METHOD_CREATE_FILE, &[(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir/b.txt"), (STORAGE_REST_LENGTH, "3")], b"abc".to_vec()).await;
    assert!(StorageCalls::keepalive(&created).0, "{}", created.text());
    let stat = calls.send("POST", STORAGE_REST_METHOD_STAT_INFO_FILE, &[(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir/b.txt")], Vec::new()).await;
    assert!(StorageCalls::keepalive(&stat).0 && !StorageCalls::keepalive(&stat).1.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_with_a_bad_argument_is_refused() {
    let (_server, calls) = started("storage-bad").await;
    let at = |name: &'static str| [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, name)];
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_APPEND_FILE, &at("../escape"), b"x".to_vec()).await.status, 403, "traversal");
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_APPEND_FILE, &at("a"), Vec::new()).await.status, 200, "an empty append is an append");
    let read_at = |offset: &'static str| [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "a"), (STORAGE_REST_OFFSET, offset), (STORAGE_REST_LENGTH, "1")];
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &read_at("-1"), Vec::new()).await.status, 403);
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &read_at("x"), Vec::new()).await.status, 403);
    let missing = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &[(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "nothing"), (STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "1")], Vec::new()).await;
    assert_eq!(missing.status, 404);
}

const BUCKET: &str = "docs";
const OBJECT: &str = "a/b.txt";

async fn with_object(tag: &str) -> (TestServer, StorageCalls) {
    let (server, calls) = started(tag).await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, OBJECT, b"object data").await;
    (server, calls)
}

fn object_at() -> [(&'static str, &'static str); 2] {
    [(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_FILE_PATH, OBJECT)]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_metadata_of_an_object_is_read_over_http() {
    let (_server, calls) = with_object("storage-meta").await;
    let xl = calls.send("GET", STORAGE_REST_METHOD_READ_XL, &object_at(), Vec::new()).await;
    assert_eq!(xl.status, 200);
    let raw: RawFileInfo = msgp_decode_bytes(&xl.body).unwrap();
    assert!(raw.buf.is_some_and(|buf| !buf.is_empty()));

    let mut query = object_at().to_vec();
    query.extend([(STORAGE_REST_HEALING, "false"), (STORAGE_REST_INCL_FREE_VERSIONS, "false")]);
    let version = calls.send("GET", STORAGE_REST_METHOD_READ_VERSION, &query, Vec::new()).await;
    assert_eq!(version.status, 200);
    let info: FileInfo = msgp_decode_bytes(&version.body).unwrap();
    assert_eq!((info.volume.as_str(), info.name.as_str(), info.size), (BUCKET, OBJECT, 11));

    let mut bad_flag = object_at().to_vec();
    bad_flag.extend([(STORAGE_REST_HEALING, "perhaps"), (STORAGE_REST_INCL_FREE_VERSIONS, "false")]);
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_VERSION, &bad_flag, Vec::new()).await.status, 403);
    let missing = [(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_FILE_PATH, "nothing")];
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_XL, &missing, Vec::new()).await.status, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_is_verified_listed_and_deleted_over_http() {
    let (server, calls) = with_object("storage-verify").await;
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().unwrap();
    let info = drive.read_version(&Ctx::background(), VersionLoc { path: StoragePath::new(BUCKET, OBJECT), ..Default::default() }, Default::default()).await.unwrap();

    let verified = calls.send("POST", STORAGE_REST_METHOD_VERIFY_FILE, &object_at(), msgp_marshal(&info).unwrap()).await;
    assert!(StorageCalls::keepalive(&verified).0, "{}", verified.text());
    let corrupt = calls.send("POST", STORAGE_REST_METHOD_VERIFY_FILE, &object_at(), b"not msgp".to_vec()).await;
    assert_eq!(corrupt.status, 403);

    let parts = ReadPartsReq { paths: vec![format!("{OBJECT}/part.1.meta")] };
    let read = calls.send("POST", STORAGE_REST_METHOD_READ_PARTS, &[(STORAGE_REST_VOLUME, BUCKET)], parts.marshal_msg(Vec::new()).unwrap()).await;
    assert!(StorageCalls::keepalive(&read).0, "{}", read.text());

    let abandoned = calls.send("POST", STORAGE_REST_METHOD_CLEAN_ABANDONED, &object_at(), Vec::new()).await;
    assert!(StorageCalls::keepalive(&abandoned).0, "{}", abandoned.text());
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_CLEAN_ABANDONED, &[(STORAGE_REST_VOLUME, ""), (STORAGE_REST_FILE_PATH, "")], Vec::new()).await.status, 200, "a call without a target is ignored");

    let versions = FileInfoVersions { volume: BUCKET.to_string(), name: OBJECT.to_string(), versions: vec![info], ..Default::default() };
    let query = [(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_TOTAL_VERSIONS, "1")];
    let deleted = calls.send("POST", STORAGE_REST_METHOD_DELETE_VERSIONS, &query, versions.marshal_msg(Vec::new()).unwrap()).await;
    let (ok, payload) = StorageCalls::keepalive(&deleted);
    assert!(ok, "{}", deleted.text());
    let errors: DeleteVersionsErrsResp = msgp_decode_bytes(&payload).unwrap();
    assert_eq!(errors.errs, [""]);
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_DELETE_VERSIONS, &[(STORAGE_REST_VOLUME, BUCKET), (STORAGE_REST_TOTAL_VERSIONS, "-1")], Vec::new()).await.status, 403);

    drive.write_all(&Ctx::background(), BUCKET.to_string(), "bulk.txt".to_string(), b"x".to_vec()).await.unwrap();
    let bulk = DeleteBulkReq { paths: vec!["bulk.txt".to_string()] };
    let result = calls.send("POST", STORAGE_REST_METHOD_DELETE_BULK, &[(STORAGE_REST_VOLUME, BUCKET)], bulk.marshal_msg(Vec::new()).unwrap()).await;
    assert!(StorageCalls::keepalive(&result).0, "{}", result.text());
    assert!(drive.read_all(&Ctx::background(), BUCKET.to_string(), "bulk.txt".to_string()).await.is_err(), "the file is deleted");
}
