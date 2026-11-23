//! What the HTTP half of the storage REST server refuses: a call without a token, a call for a drive that has not come up,
//! arguments that do not parse, bodies that are not what the call reads, and a read that fails in the middle.
use super::scripted_drive::ScriptedDrive;
use super::server::TestServer;
use crate::cmd::storage_rest_server::{StorageHttp, StorageRESTServer, log_stream_error, storage_http_router};
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_hash::internal::hash;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::storage_rest_client::msgp_marshal;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_rpc_proto::cmd::{
    STORAGE_REST_BITROT_ALGO, STORAGE_REST_BITROT_HASH, STORAGE_REST_FILE_PATH,
    STORAGE_REST_HEALING, STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH,
    STORAGE_REST_METHOD_APPEND_FILE, STORAGE_REST_METHOD_CLEAN_ABANDONED,
    STORAGE_REST_METHOD_CREATE_FILE, STORAGE_REST_METHOD_DELETE_BULK,
    STORAGE_REST_METHOD_DELETE_VERSIONS, STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS, STORAGE_REST_VERSION, STORAGE_REST_VOLUME,
};
use s3lite_services::cmd::{AppState, AuthPorts, PoolDecommissionControl, TierLookup, authenticate_node};
use s3lite_types::cmd::{FileInfo, HTTPRangeSpecMethods, ObjectPartInfo, ReadPartsReq, endpoint};
use s3lite_types::cmd::storage_errors::StorageError;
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
use axum::body::Body;
use bytes::Bytes;
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use tower::ServiceExt;

const VOLUME: &str = "refusevol";
const FILE: &str = "dir/a.txt";

const CALLS: [(&str, &str); 13] = [
    ("POST", STORAGE_REST_METHOD_HEALTH),
    ("POST", STORAGE_REST_METHOD_APPEND_FILE),
    ("POST", STORAGE_REST_METHOD_CREATE_FILE),
    ("POST", STORAGE_REST_METHOD_DELETE_VERSIONS),
    ("POST", STORAGE_REST_METHOD_VERIFY_FILE),
    ("POST", STORAGE_REST_METHOD_STAT_INFO_FILE),
    ("POST", STORAGE_REST_METHOD_CLEAN_ABANDONED),
    ("POST", STORAGE_REST_METHOD_DELETE_BULK),
    ("POST", STORAGE_REST_METHOD_READ_PARTS),
    ("GET", STORAGE_REST_METHOD_READ_FILE_STREAM),
    ("GET", STORAGE_REST_METHOD_READ_VERSION),
    ("GET", STORAGE_REST_METHOD_READ_XL),
    ("GET", STORAGE_REST_METHOD_READ_FILE),
];

struct Calls {
    router: axum::Router,
    prefix: String,
    token: String,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The text a keep-alive reply carries after its failure byte.
    fn failure(&self) -> Option<String> {
        let body: Vec<u8> = self.body.iter().copied().skip_while(|byte| *byte == b' ').collect();
        (body.first() == Some(&1)).then(|| String::from_utf8_lossy(&body[1..]).into_owned())
    }
}

fn now_nanos() -> String {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_string()
}

impl Calls {
    /// The calls of the first drive of the node, or of a drive the node does not have.
    fn of(server: &TestServer, drive_path: Option<&str>) -> Calls {
        let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().expect("the node has a drive");
        let mut endpoint = drive.endpoint();
        if let Some(path) = drive_path {
            endpoint.url.path = path.to_string();
        }
        let key = path_join(&[STORAGE_REST_PREFIX, endpoint.path.as_str()]);
        let storage = StorageRESTServer { endpoint, drives: server.app.infra.drives.clone(), meta: server.app.cells.rt.meta_prefix(), app: server.app };
        let router = storage_http_router(StorageHttp { servers: HashMap::from([(key.clone(), std::sync::Arc::new(storage))]) });
        Calls { router, prefix: format!("{key}/{STORAGE_REST_VERSION}"), token: server.internode_token() }
    }

    async fn run(&self, request: http::request::Builder, body: Body) -> Answer {
        let response = self.router.clone().oneshot(request.body(body).unwrap()).await.unwrap();
        let (parts, body) = response.into_parts();
        Answer { status: parts.status.as_u16(), body: axum::body::to_bytes(body, 64 << 20).await.unwrap().to_vec() }
    }

    fn request(&self, method: &str, call: &str, query: &[(&str, &str)]) -> http::request::Builder {
        let query: Vec<String> = query.iter().map(|(key, value)| format!("{key}={}", percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC))).collect();
        http::Request::builder().method(method).uri(format!("{}{call}?{}", self.prefix, query.join("&")))
    }

    fn authorized(&self, request: http::request::Builder) -> http::request::Builder {
        request.header("authorization", format!("Bearer {}", self.token)).header("x-minio-time", now_nanos())
    }

    /// A call with its length declared.
    async fn send(&self, method: &str, call: &str, query: &[(&str, &str)], body: Vec<u8>) -> Answer {
        let request = self.authorized(self.request(method, call, query)).header("content-length", body.len());
        self.run(request, Body::from(body)).await
    }

    /// A call whose body has no declared length.
    async fn send_chunked(&self, method: &str, call: &str, query: &[(&str, &str)], body: &'static [u8]) -> Answer {
        let stream = futures::stream::iter(vec![Ok::<_, std::io::Error>(Bytes::from_static(body))]);
        self.run(self.authorized(self.request(method, call, query)), Body::from_stream(stream)).await
    }
}

async fn started(tag: &str) -> (TestServer, Calls) {
    let server = TestServer::start(tag).await;
    let drive = server.app.infra.drives.snapshot().into_iter().flatten().next().unwrap();
    drive.make_vol(&Ctx::background(), VOLUME.to_string()).await.unwrap();
    drive.write_all(&Ctx::background(), VOLUME.to_string(), FILE.to_string(), b"hello world".to_vec()).await.unwrap();
    let calls = Calls::of(&server, None);
    (server, calls)
}

#[tokio::test(flavor = "multi_thread")]
async fn no_call_is_served_without_a_token() {
    let (_server, calls) = started("refuse-token").await;
    for (method, call) in CALLS {
        let bare = calls.run(calls.request(method, call, &[]), Body::empty()).await;
        assert_eq!(bare.status, 401, "{call}: {}", bare.text());
        let no_scheme = calls.run(calls.request(method, call, &[]).header("authorization", "Basic abc"), Body::empty()).await;
        assert_eq!(no_scheme.status, 401, "{call} with another scheme");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_call_is_served_for_a_drive_that_has_not_come_up() {
    let (server, _calls) = started("refuse-drive").await;
    let nowhere = Calls::of(&server, Some("/nowhere"));
    for (method, call) in CALLS {
        let answer = nowhere.send(method, call, &[], Vec::new()).await;
        assert_eq!(answer.status, 403, "{call}");
        assert!(answer.text().contains(&StorageError::DiskNotFound.to_string()), "{call}: {}", answer.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_that_is_not_of_this_version_or_a_drive_is_not_found() {
    let (_server, calls) = started("refuse-version").await;
    let other_version = Calls { router: calls.router.clone(), prefix: calls.prefix.replace(STORAGE_REST_VERSION, "v1"), token: calls.token.clone() };
    assert_eq!(other_version.send("POST", STORAGE_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 404);
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_HEALTH, &[], Vec::new()).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_append_needs_the_length_it_declares() {
    let (_server, calls) = started("refuse-append").await;
    let file = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE)];
    let chunked = calls.send_chunked("POST", STORAGE_REST_METHOD_APPEND_FILE, &file, b"abc").await;
    assert_eq!(chunked.status, 403, "{}", chunked.text());
    let short = calls.authorized(calls.request("POST", STORAGE_REST_METHOD_APPEND_FILE, &file)).header("content-length", 10);
    let answer = calls.run(short, Body::from("abc")).await;
    assert_eq!(answer.status, 403);
    assert!(answer.text().contains("unexpected EOF"), "{}", answer.text());
}

fn broken_body() -> Body {
    let chunks = vec![Ok(Bytes::from_static(b"some")), Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset by peer"))];
    Body::from_stream(futures::stream::iter(chunks))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_breaks_off_is_refused_by_the_calls_that_read_it() {
    let (_server, calls) = started("refuse-broken-body").await;
    let file = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE)];
    let append = calls.authorized(calls.request("POST", STORAGE_REST_METHOD_APPEND_FILE, &file)).header("content-length", 100);
    assert_eq!(calls.run(append, broken_body()).await.status, 403);
    let versions = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_TOTAL_VERSIONS, "1")];
    let delete = calls.authorized(calls.request("POST", STORAGE_REST_METHOD_DELETE_VERSIONS, &versions));
    assert_eq!(calls.run(delete, broken_body()).await.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_of_what_is_not_there_is_refused_with_the_status_of_the_reason() {
    let (_server, calls) = started("refuse-reads").await;
    let missing = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir/missing.txt")];
    let mut version = missing.to_vec();
    version.extend([(STORAGE_REST_HEALING, "false"), (STORAGE_REST_INCL_FREE_VERSIONS, "false")]);
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_VERSION, &version, Vec::new()).await.status, 404);
    let mut ranged = missing.to_vec();
    ranged.extend([(STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "4")]);
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &ranged, Vec::new()).await.status, 404);
    let past_the_end = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE), (STORAGE_REST_OFFSET, "5"), (STORAGE_REST_LENGTH, "100")];
    assert_eq!(calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &past_the_end, Vec::new()).await.status, 403);
    let directory = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "dir"), (STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "4")];
    let streamed = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &directory, Vec::new()).await;
    assert_ne!(streamed.status, 200, "a directory is no file: {}", streamed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keep_alive_call_that_the_drive_refuses_says_why() {
    let (_server, calls) = started("refuse-keepalive-guard").await;
    let parts = ReadPartsReq { paths: vec!["../outside/part.1.meta".to_string()] };
    let answer = calls.send("POST", STORAGE_REST_METHOD_READ_PARTS, &[(STORAGE_REST_VOLUME, VOLUME)], parts.marshal_msg(Vec::new()).unwrap()).await;
    assert!(answer.failure().is_some_and(|reason| reason.contains(&StorageError::FileAccessDenied.to_string())), "{:?}", answer.body);
    let uncheckable = FileInfo { parts: vec![ObjectPartInfo { size: 10, ..Default::default() }], ..Default::default() };
    let file = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE)];
    let verified = calls.send("POST", STORAGE_REST_METHOD_VERIFY_FILE, &file, msgp_marshal(&uncheckable).unwrap()).await;
    assert!(verified.failure().is_some_and(|reason| reason.contains(&StorageError::FileCorrupt.to_string())), "{:?}", verified.body);
    let without_path = calls.send("POST", STORAGE_REST_METHOD_CLEAN_ABANDONED, &[(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, "")], Vec::new()).await;
    assert_eq!((without_path.status, without_path.body.is_empty()), (200, true), "a call without a path is ignored");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_arguments_of_a_call_are_parsed_before_it_runs() {
    let (_server, calls) = started("refuse-arguments").await;
    let file = |extra: &[(&'static str, &'static str)]| {
        let mut query = vec![(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE)];
        query.extend_from_slice(extra);
        query
    };
    let created = calls.send("POST", STORAGE_REST_METHOD_CREATE_FILE, &file(&[(STORAGE_REST_LENGTH, "many")]), b"abc".to_vec()).await;
    assert_eq!(created.status, 403, "{}", created.text());
    let streamed = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &file(&[(STORAGE_REST_OFFSET, "x"), (STORAGE_REST_LENGTH, "1")]), Vec::new()).await;
    assert_eq!(streamed.status, 403);
    let past_the_end = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &file(&[(STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "1000")]), Vec::new()).await;
    assert_ne!(past_the_end.body.as_slice(), b"hello world".as_slice(), "{} {}", past_the_end.status, past_the_end.text());
    let streamed_length = calls.send("GET", STORAGE_REST_METHOD_READ_FILE_STREAM, &file(&[(STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "x")]), Vec::new()).await;
    assert_eq!(streamed_length.status, 403);
    let read_length = calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &file(&[(STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "x")]), Vec::new()).await;
    assert_eq!(read_length.status, 403);
    let negative_length = calls.send("GET", STORAGE_REST_METHOD_READ_FILE, &file(&[(STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "-1")]), Vec::new()).await;
    assert_eq!(negative_length.status, 403);
    let flags = calls.send("GET", STORAGE_REST_METHOD_READ_VERSION, &file(&[(STORAGE_REST_HEALING, "false"), (STORAGE_REST_INCL_FREE_VERSIONS, "maybe")]), Vec::new()).await;
    assert_eq!(flags.status, 403);
    let versions = calls.send("POST", STORAGE_REST_METHOD_DELETE_VERSIONS, &[(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_TOTAL_VERSIONS, "some")], Vec::new()).await;
    assert_eq!(versions.status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_with_a_bitrot_hash_is_verified_against_it() {
    let (_server, calls) = started("refuse-bitrot").await;
    let hash = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"hello world"));
    let verified = |hash: &str| {
        let hash = hash.to_string();
        let query = vec![(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE), (STORAGE_REST_OFFSET, "0"), (STORAGE_REST_LENGTH, "11"), (STORAGE_REST_BITROT_ALGO, "sha256"), (STORAGE_REST_BITROT_HASH, &hash)];
        let query: Vec<String> = query.iter().map(|(key, value)| format!("{key}={value}")).collect();
        let request = http::Request::builder().method("GET").uri(format!("{}{}?{}", calls.prefix, STORAGE_REST_METHOD_READ_FILE, query.join("&")));
        calls.authorized(request)
    };
    let intact = calls.run(verified(&hash), Body::empty()).await;
    assert_eq!((intact.status, intact.body.as_slice()), (200, b"hello world".as_slice()));
    let wrong = calls.run(verified(&"0".repeat(64)), Body::empty()).await;
    assert_eq!(wrong.status, 403, "a hash that does not match the bytes");
    let not_hex = calls.run(verified("not-hex"), Body::empty()).await;
    assert_eq!(not_hex.status, 403, "{}", not_hex.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_body_that_is_not_what_the_call_reads_is_refused() {
    let (_server, calls) = started("refuse-bodies").await;
    let volume = [(STORAGE_REST_VOLUME, VOLUME)];
    let file = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_FILE_PATH, FILE)];
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_READ_PARTS, &volume, b"not msgp".to_vec()).await.status, 403);
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_DELETE_BULK, &volume, b"not msgp".to_vec()).await.status, 403);
    let versions = [(STORAGE_REST_VOLUME, VOLUME), (STORAGE_REST_TOTAL_VERSIONS, "1")];
    assert_eq!(calls.send("POST", STORAGE_REST_METHOD_DELETE_VERSIONS, &versions, b"not msgp".to_vec()).await.status, 403);
    assert_eq!(calls.send_chunked("POST", STORAGE_REST_METHOD_VERIFY_FILE, &file, b"not msgp").await.status, 403, "a body without a declared length");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keep_alive_calls_say_why_they_failed() {
    let (_server, calls) = started("refuse-keepalive").await;
    let missing = [(STORAGE_REST_VOLUME, "novolume"), (STORAGE_REST_FILE_PATH, FILE)];
    for call in [STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_CLEAN_ABANDONED] {
        let answer = calls.send("POST", call, &missing, Vec::new()).await;
        assert_eq!(answer.status, 200, "{call}");
        assert!(answer.failure().is_some(), "{call}: {:?}", answer.body);
    }
    let parts = ReadPartsReq { paths: vec!["dir/part.1.meta".to_string()] };
    let answer = calls.send("POST", STORAGE_REST_METHOD_READ_PARTS, &[(STORAGE_REST_VOLUME, "novolume")], parts.marshal_msg(Vec::new()).unwrap()).await;
    assert!(answer.failure().is_none(), "the call itself worked");
    assert!(answer.body.windows(8).any(|window| window == b"novolume"), "the volume that is missing is named for the part: {:?}", answer.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_stream_that_breaks_off_ends_the_reply_with_the_failure() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.iam.active_cred.write() = crate::internal::auth::Credentials { access_key: "rootaccesskey".into(), secret_key: "rootsecretkey1234".into(), ..Default::default() };
    let drive = ScriptedDrive::with_resetting_streams("/mnt/resetting");
    let endpoint = drive.endpoint();
    app.infra.drives.replace_map(HashMap::from([(endpoint.string(), std::sync::Arc::new(drive) as std::sync::Arc<dyn StorageAPI>)]));
    let key = path_join(&[STORAGE_REST_PREFIX, endpoint.path.as_str()]);
    let storage = StorageRESTServer { endpoint, drives: app.infra.drives.clone(), meta: app.cells.rt.meta_prefix(), app };
    let router = storage_http_router(StorageHttp { servers: HashMap::from([(key.clone(), std::sync::Arc::new(storage))]) });
    let token = authenticate_node("rootaccesskey", "rootsecretkey1234").expect("a token");
    let uri = format!("{key}/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_READ_FILE_STREAM}?{STORAGE_REST_VOLUME}=vol&{STORAGE_REST_FILE_PATH}=file&{STORAGE_REST_OFFSET}=0&{STORAGE_REST_LENGTH}=100");
    let request = http::Request::builder().method("GET").uri(uri).header("authorization", format!("Bearer {token}")).header("x-minio-time", now_nanos()).body(Body::empty()).unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), 200, "the reply starts before the read breaks off");
    assert!(axum::body::to_bytes(response.into_body(), 1 << 20).await.is_err(), "the body ends with the failure of the read");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_stream_that_fails_is_logged_unless_its_client_is_gone() {
    let ctx = Ctx::background();
    assert!(log_stream_error(&ctx, &std::io::Error::from(std::io::ErrorKind::UnexpectedEof)));
    assert!(!log_stream_error(&ctx, &std::io::Error::from(std::io::ErrorKind::ConnectionReset)));
}
