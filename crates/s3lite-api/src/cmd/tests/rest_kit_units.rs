//! The kit of the REST surfaces under the admin API, the STS and the internode servers: how a call answers on a node that has not
//! started, the proxying of a call to another node, the STS form, the route tables, the error replies, the keep-alive replies and
//! the streamed replies.
use super::server::TestServer;
use crate::cmd::rest_kit::routes::{Claim, RouteReq, RouteTable};
use crate::cmd::rest_kit::{self, AdminCall, Frame, RestReq, StreamKind, StreamOut, json_line, keepalive_response, ok_json_line, pump, stream_reply};
use crate::cmd::admin_handlers_site_replication::failed;
use crate::cmd::api_v1::admin_routes;
use crate::cmd::peer_rest_server::{failed_speed_test, reply};
use crate::cmd::sts_errors::ERR_STS_INTERNAL_ERROR;
use crate::cmd::sts_handlers::STS_LDAP_LOGIN_RETRY_AFTER_SEC;
use s3lite_kernel::domain::kernel::pathjoin::get_key_separator;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_rpc_proto::cmd::AuthTokenError;
use s3lite_services::cmd::{
    AppState, AuthPorts, DataUsageCacheIO, IamStoreSlots, PoolDecommissionControl, SRV_STORE_NAME,
    STS_REQUEST_BODY_LIMIT, SrDepsPorts, TierLookup, internal, target,
};
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::cmd::endpoint::{Endpoint, ProxyEndpoint, url};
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
use crate::pkg::policy;
use anyhow::anyhow;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use futures::FutureExt;
use http::{Method, StatusCode};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

fn fresh() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn call_on(app: &'static AppState, request: http::Request<Body>) -> AdminCall {
    AdminCall::new(app, "Test", RestReq::new(request), (Ctx::background(), HashMap::new()))
}

fn get(path: &str) -> http::Request<Body> {
    http::Request::builder().uri(path).header("host", "127.0.0.1:9000").body(Body::empty()).unwrap()
}

async fn text(response: Response) -> (u16, String) {
    let (parts, body) = response.into_parts();
    (parts.status.as_u16(), String::from_utf8_lossy(&axum::body::to_bytes(body, 1 << 20).await.unwrap()).into_owned())
}

/// A body that cannot be encoded as JSON.
struct Unencodable;

impl serde::Serialize for Unencodable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("this value has no JSON form"))
    }
}

#[tokio::test]
async fn a_call_on_a_node_that_has_not_started_is_answered_server_not_initialized() {
    let app = fresh();
    let call = call_on(app, get("/api/v1/users"));
    let refused = call.auth(policy::LIST_USERS_ADMIN_ACTION).await.err().expect("no object layer");
    assert_eq!(text(refused.0).await.0, 503);
    let signed = call.signed().await.err().expect("no object layer");
    assert_eq!(text(signed.0).await.0, 503);
    let (status, body) = text(admin_routes(app).oneshot(get("/api/v1/users")).await.unwrap()).await;
    assert_eq!(status, 503, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_signed_with_the_wrong_secret_or_by_a_user_without_rights_is_refused_before_it_runs() {
    let server = TestServer::start("kit-auth").await;
    server.make_bucket("docs").await;
    let wrong = server.send(server.call("GET", "/api/v1/users").as_user("rootaccesskey", "not-the-secret-123")).await;
    assert_eq!(wrong.status, 403, "{}", wrong.text());
    assert_eq!(server.put("/api/v1/users/bob", r#"{"secretKey":"bob-secret-1234","status":"enabled"}"#).await.status, 200);
    for path in ["/api/v1/buckets/docs/replication/metrics", "/api/v1/profiling/start?profilerType=cpu", "/api/v1/idp/openid/accesskeys-bulk?all=true"] {
        let bob = server.send(server.call("GET", path).as_user("bob", "bob-secret-1234")).await;
        assert_eq!(bob.status / 100, 4, "{path}: {}", bob.text());
        let unsigned = server.send(server.call("GET", path).as_user("rootaccesskey", "not-the-secret-123")).await;
        assert_eq!(unsigned.status / 100, 4, "{path}: {}", unsigned.text());
    }
}

#[tokio::test]
async fn a_body_larger_than_its_limit_is_refused_by_its_declared_length() {
    let request = http::Request::builder().uri("/api/v1/config").header("content-length", "100").body(Body::from(vec![b'x'; 100])).unwrap();
    let mut call = call_on(fresh(), request);
    let refused = call.body_within(10).await.err().expect("a body of 100 bytes against a limit of 10");
    assert_eq!(text(refused.0).await.0, 400);
}

#[tokio::test]
async fn a_value_without_a_json_form_is_an_internal_error_of_the_reply() {
    let call = call_on(fresh(), get("/api/v1/info"));
    let failed = call.ok_json(&Unencodable).err().expect("the value does not encode");
    let (status, body) = text(failed.0).await;
    assert_eq!(status, 500);
    assert!(body.contains("no JSON form"), "{body}");
    assert!(json_line(&Unencodable).is_none());
    let failed_line = ok_json_line(&call, &Unencodable).err().expect("the value does not encode");
    assert_eq!(text(failed_line.0).await.0, 500);
}

/// A second node: it answers what is proxied to it.
async fn target_node() -> TestServer {
    TestServer::start_listening("kit-proxy-target").await
}

fn proxy_endpoint(address: &str, is_local: bool) -> ProxyEndpoint {
    let url = s3lite_urlkit::URL { scheme: "http".to_string(), host: address.to_string(), ..Default::default() };
    ProxyEndpoint { endpoint: Endpoint { url, is_local, ..Default::default() }, transport: None }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_is_proxied_to_the_node_a_token_or_a_host_names() {
    let target = target_node().await;
    let source = fresh();
    *source.cells.rt.proxy_endpoints.write() = vec![proxy_endpoint("127.0.0.1:9", true), proxy_endpoint(target.address(), false), proxy_endpoint("127.0.0.1:9", false)];
    let call = call_on(source, get("/api/v1/info"));

    let reply = call.proxy_by_node(1, false).await.expect("the other node answers");
    assert_eq!(reply.status(), StatusCode::FORBIDDEN, "an unsigned call is refused by the node it was proxied to");
    assert!(call.proxy_by_node(0, false).await.is_none(), "the node itself is not proxied to");
    assert!(call.proxy_by_node(7, false).await.is_none(), "there is no such node");
    assert!(call.proxy_by_node(2, false).await.is_none(), "a node that is not reachable gives no reply");
    assert!(call.proxy_by_node(2, true).await.is_none(), "a failed proxying is no reply of the other node");

    let token = format!("sequence{}1", get_key_separator());
    let (sub_token, proxied) = call.proxy_by_token(&token, Bytes::new(), false).await;
    assert_eq!(sub_token, "sequence");
    assert_eq!(proxied.expect("the node of the token answers").status(), StatusCode::FORBIDDEN);
    let (failed_token, failed) = call.proxy_by_token(&format!("sequence{}2", get_key_separator()), Bytes::new(), true).await;
    assert_eq!(failed_token, "sequence");
    assert!(failed.expect("the failure of the proxying is the reply of a token").status().is_server_error());
    let (silent_token, silent) = call.proxy_by_token(&format!("sequence{}2", get_key_separator()), Bytes::new(), false).await;
    assert!((silent_token.as_str(), silent.is_none()) == ("sequence", true));
    let (own_token, own) = call.proxy_by_token("sequence", Bytes::new(), false).await;
    assert!((own_token.as_str(), own.is_none()) == ("sequence", true), "a token without a node is this node's");

    assert!(call.proxy_to_host(target.address()).await.is_some());
    assert!(call.proxy_to_host("127.0.0.1:9").await.is_none(), "a host of this node, or one nobody serves, is not proxied to");
    assert!(call.proxy_to_host("nobody:1").await.is_none());
}

#[test]
fn the_form_of_an_sts_call_is_its_body_then_its_query() {
    let form = "application/x-www-form-urlencoded; charset=utf-8";
    let values = rest_kit::sts_form_values("Action=AssumeRole&Version=2011-06-15&Extra=2", form, b"Action=Other&Extra=1").expect("a form");
    assert_eq!(values.0["Action"], ["Other", "AssumeRole"], "the body comes first");
    assert_eq!(values.0["Extra"], ["1", "2"]);
    let query_only = rest_kit::sts_form_values("Action=AssumeRole", "text/plain", b"Action=Ignored").expect("a form");
    assert_eq!(query_only.0["Action"], ["AssumeRole"], "the body of another content type is not a form");
    assert!(rest_kit::sts_form_values("Action=%zz", form, b"").is_err(), "a malformed pair of the query");
    assert!(rest_kit::sts_form_values("", form, b"a=%zz").is_err(), "a malformed pair of the body");
    assert!(rest_kit::is_form_content_type("Application/X-WWW-Form-Urlencoded"));
    assert!(!rest_kit::is_form_content_type(""));
}

#[tokio::test]
async fn the_body_of_an_sts_call_is_read_only_for_a_form_and_only_up_to_its_limit() {
    let form = |body: Vec<u8>| http::Request::builder().method("POST").uri("/").header("content-type", "application/x-www-form-urlencoded").header("content-length", body.len()).body(Body::from(body)).unwrap();
    let mut small = call_on(fresh(), form(b"Action=AssumeRole".to_vec()));
    assert_eq!(small.sts_body().await.expect("a small form"), Bytes::from_static(b"Action=AssumeRole"));
    let mut plain = call_on(fresh(), http::Request::builder().method("POST").uri("/").header("content-type", "text/plain").body(Body::from("ignored")).unwrap());
    assert!(plain.sts_body().await.expect("not a form").is_empty());
    let mut large = call_on(fresh(), form(vec![b'a'; usize::try_from(STS_REQUEST_BODY_LIMIT).unwrap() + 1]));
    assert_eq!(large.sts_body().await.expect_err("past the limit").to_string(), "http: POST too large");
    let mut unreadable = call_on(fresh(), form(b"a=%zz".to_vec()));
    let refused = unreadable.sts_read_form().await.err().expect("a malformed form");
    assert_eq!(text(refused.0).await.0, 400);
}

#[tokio::test]
async fn an_sts_call_that_is_throttled_is_told_when_to_try_again_and_an_internal_error_is_a_500() {
    let call = call_on(fresh(), get("/"));
    let (status, body) = text(call.sts_throttled().0).await;
    assert_eq!(status, 429);
    assert!(body.contains("Error"), "{body}");
    let throttled = call.sts_throttled().0;
    assert_eq!(throttled.headers().get("retry-after").and_then(|value| value.to_str().ok()), Some(STS_LDAP_LOGIN_RETRY_AFTER_SEC.to_string().as_str()));
    let internal = call.sts_fail(ERR_STS_INTERNAL_ERROR, &anyhow!("the identity provider broke"));
    let (status, body) = text(internal.0).await;
    assert_eq!(status, 500);
    assert!(body.contains("the identity provider broke"), "{body}");
}

fn answer_with(text: &'static str) -> rest_kit::routes::Native {
    Arc::new(move |request: RestReq, vars: HashMap<String, String>| {
        let mut names: Vec<String> = vars.iter().map(|(key, value)| format!("{key}={value}")).collect();
        names.sort();
        let reply = format!("{text} {} {}", request.method, names.join(","));
        async move { Response::new(Body::from(reply)) }.boxed()
    })
}

#[tokio::test]
async fn a_route_table_picks_by_method_query_and_matcher_and_says_why_a_call_found_nothing() {
    let mut table = RouteTable::new("/t");
    table.route(&[Method::GET], "/plain").native(answer_with("plain"));
    table.route(&[Method::GET], "/query").queries(&["mode", "fast", "id", "{id:[0-9]+}", "free", "{any}"]).native(answer_with("query"));
    table.route(&[Method::GET], "/query").matcher(|request: &RouteReq| request.headers.contains_key("x-special")).native(answer_with("special"));
    table.route(&[Method::GET], "/rest/{name:.*}").no_compress().native(answer_with("rest"));
    table.route(&[Method::GET], "/silent");
    let router = table.into_router();
    let ask = |method: &'static str, uri: &'static str, special: bool| {
        let mut request = http::Request::builder().method(method).uri(uri);
        if special {
            request = request.header("x-special", "1");
        }
        let router = router.clone();
        async move { text(router.oneshot(request.body(Body::empty()).unwrap()).await.unwrap()).await }
    };
    assert_eq!(ask("GET", "/t/plain", false).await, (200, "plain GET ".to_string()));
    assert_eq!(ask("GET", "/t/query?mode=fast&id=42&free=whatever", false).await, (200, "query GET any=whatever,id=42".to_string()));
    assert_eq!(ask("GET", "/t/query?mode=slow&id=42&free=x", true).await, (200, "special GET ".to_string()));
    assert_eq!(ask("GET", "/t/rest/a/b", false).await, (200, "rest GET name=a/b".to_string()));
    let (status, body) = ask("GET", "/t/query?mode=slow&id=42&free=x", false).await;
    assert_eq!(status, 404, "{body}");
    let (status, body) = ask("POST", "/t/plain", false).await;
    assert_eq!(status, 405);
    assert!(body.contains("MethodNotAllowed") || body.contains("not allowed"), "{body}");
    assert_eq!(ask("GET", "/t/silent", false).await.0, 404, "a route without a handler serves nothing");
    assert_eq!(ask("GET", "/t/missing", false).await.0, 404);
}

#[test]
fn a_table_claims_the_calls_its_literal_routes_serve() {
    let mut table = RouteTable::new("");
    table.route(&[Method::POST], "/").queries(&["Action", "AssumeRole"]);
    let claim: Claim = table.claim();
    let claims = |method: Method, uri: &str| claim.matches(&RouteReq { method: &method, uri: &uri.parse().unwrap(), headers: &http::HeaderMap::new() });
    assert!(claims(Method::POST, "/?Action=AssumeRole"));
    assert!(!claims(Method::POST, "/?Action=Other"));
    assert!(!claims(Method::GET, "/?Action=AssumeRole"));
    assert!(!claims(Method::POST, "/elsewhere?Action=AssumeRole"));
}

#[test]
fn a_storage_error_answers_with_the_status_that_tells_the_client_what_happened() {
    let status = |error: anyhow::Error| rest_kit::StorageErr(error).status().as_u16();
    assert_eq!(status(StorageError::DiskStale.into()), 412);
    assert_eq!(status(StorageError::FileNotFound.into()), 404);
    assert_eq!(status(StorageError::FileVersionNotFound.into()), 404);
    assert_eq!(status(AuthTokenError::NoAuthToken.into()), 401);
    assert_eq!(status(anyhow!("context canceled")), 499);
    assert_eq!(status(anyhow!("context deadline exceeded")), 499);
    assert_eq!(status(anyhow!("something else")), 403);
}

#[test]
fn a_header_that_cannot_be_written_is_left_out_of_a_reply() {
    let mut reply = rest_kit::empty_reply();
    rest_kit::set_header(&mut reply, "x-fine", "yes");
    rest_kit::set_header(&mut reply, "bad name", "no");
    rest_kit::set_header(&mut reply, "x-bad-value", "line\nbreak");
    assert_eq!(reply.headers().len(), 1);
    assert_eq!(reply.headers()["x-fine"], "yes");
}

#[tokio::test]
async fn a_body_larger_than_its_limit_cannot_be_read() {
    let mut request = RestReq::new(http::Request::builder().body(Body::from(vec![b'x'; 100])).unwrap());
    assert!(request.body_bytes(10).await.is_err());
}

fn gone_after_work() -> (Arc<AtomicBool>, rest_kit::KeepAlive) {
    let finished = Arc::new(AtomicBool::new(false));
    let flag = finished.clone();
    let work = async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        flag.store(true, Ordering::SeqCst);
        Ok(b"payload".to_vec())
    };
    (finished, work.boxed())
}

#[tokio::test(start_paused = true)]
async fn a_keep_alive_operation_runs_to_its_end_when_the_client_has_left() {
    let (finished, work) = gone_after_work();
    drop(keepalive_response(work, Ctx::background(), None).await);
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(finished.load(Ordering::SeqCst), "the operation was not stopped with the reply");
}

#[tokio::test(start_paused = true)]
async fn a_keep_alive_reply_is_filler_then_a_success_byte_and_the_payload() {
    let (_finished, work) = gone_after_work();
    let reply = keepalive_response(work, Ctx::background(), None).await;
    let body = axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap();
    assert_eq!(body.as_ref(), b"  \x00payload");
}

#[tokio::test(start_paused = true)]
async fn a_keep_alive_reply_that_waits_for_the_request_body_starts_when_it_is_read_or_the_request_ends() {
    let read = CancellationToken::new();
    read.cancel();
    let work = async { Ok(b"after".to_vec()) }.boxed();
    let reply = keepalive_response(work, Ctx::background(), Some(read)).await;
    assert_eq!(axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap().as_ref(), b"\x00after");

    let ended = Ctx::background();
    ended.cancel();
    let work = async { Err(anyhow!("it failed")) }.boxed();
    let reply = keepalive_response(work, ended, Some(CancellationToken::new())).await;
    assert_eq!(axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap().as_ref(), b"\x01it failed");

    let work = async { Ok(b"quick".to_vec()) }.boxed();
    let reply = keepalive_response(work, Ctx::background(), Some(CancellationToken::new())).await;
    assert_eq!(axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap().as_ref(), b"\x00quick", "an operation that ends before the body was read ends the wait");
}

fn collected(encode_all: impl FnMut(Frame<Vec<u8>>) -> Option<Bytes>) -> impl FnMut(Frame<Vec<u8>>) -> Option<Bytes> {
    encode_all
}

#[tokio::test(start_paused = true)]
async fn a_pump_forwards_items_and_fills_the_gaps_until_the_client_is_gone() {
    let (out, mut receiver) = StreamOut::channel();
    let (items, source) = mpsc::channel(4);
    let ctx = Ctx::background();
    let task = tokio::spawn({
        let (out, ctx) = (out.clone(), ctx.clone());
        async move { pump(&out, &ctx, source, Duration::from_secs(1), collected(rest_kit::chunk_frames(b" "))).await }
    });
    items.send(b"one".to_vec()).await.unwrap();
    assert_eq!(receiver.recv().await.unwrap().as_ref(), b"one");
    assert_eq!(receiver.recv().await.unwrap().as_ref(), b" ", "a second of silence is filled");
    drop(receiver);
    items.send(b"two".to_vec()).await.unwrap();
    task.await.unwrap();
    assert!(!out.send(Bytes::from_static(b"late")).await, "the client is gone");
}

#[tokio::test(start_paused = true)]
async fn a_pump_stops_when_its_context_ends_or_its_source_closes() {
    let (out, _receiver) = StreamOut::channel();
    let (_items, source) = mpsc::channel::<Vec<u8>>(1);
    let ctx = Ctx::background();
    let cancelled = ctx.clone();
    let task = tokio::spawn(async move { pump(&out, &cancelled, source, Duration::from_secs(1), rest_kit::chunk_frames(b" ")).await });
    ctx.cancel();
    task.await.unwrap();

    let (out, _receiver) = StreamOut::channel();
    let (items, source) = mpsc::channel::<Vec<u8>>(1);
    drop(items);
    pump(&out, &Ctx::background(), source, Duration::from_secs(1), rest_kit::chunk_frames(b" ")).await;
}

#[tokio::test]
async fn a_streamed_reply_keeps_its_task_until_the_client_leaves() {
    let call = call_on(fresh(), get("/api/v1/trace"));
    let (started, finished) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (seen_start, seen_end) = (started.clone(), finished.clone());
    let reply = stream_reply(&call, StreamKind::Event, move |out, ctx| async move {
        seen_start.store(true, Ordering::SeqCst);
        assert!(out.send(Bytes::from_static(b"event")).await);
        ctx.cancelled().await;
        seen_end.store(true, Ordering::SeqCst);
    });
    assert_eq!(reply.headers()["content-type"], "text/event-stream");
    assert_eq!(reply.headers()["x-accel-buffering"], "no");
    let mut body = reply.into_body().into_data_stream();
    assert_eq!(futures::StreamExt::next(&mut body).await.unwrap().unwrap().as_ref(), b"event");
    drop(body);
    for _ in 0..100 {
        if finished.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(started.load(Ordering::SeqCst) && finished.load(Ordering::SeqCst), "the context of the task ends with the body");
    let lines = stream_reply(&call, StreamKind::JsonLines, |_out, _ctx| async {});
    assert_eq!(lines.headers()["content-type"], "application/json");
}

#[test]
fn what_a_zip_sink_and_a_shared_buffer_take_is_what_the_archive_and_the_stream_hold() {
    use std::io::Write;
    let shared = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut sink = rest_kit::admin_zipbuf::SharedSink(shared.clone());
    sink.write_all(b"ab").unwrap();
    sink.flush().unwrap();
    assert_eq!(shared.lock().unwrap().as_slice(), b"ab");
    let mut buffer = crate::cmd::peer_rest_server::MrfBuffer::default();
    buffer.write_all(b"cd").unwrap();
    buffer.flush().unwrap();
    assert_eq!(buffer.take(), b"cd");
    assert!(buffer.take().is_empty(), "the bytes are handed over once");
}

#[test]
fn an_archive_is_a_zip_reply() {
    let mut zip = rest_kit::ZipBuf::new();
    zip.add("a.txt", 0o600, s3lite_time::Timestamp::now(), b"alpha").unwrap();
    let reply = zip.into_reply().expect("a reply");
    assert_eq!(reply.headers()["content-type"], "application/zip");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_without_its_notification_system_has_not_started_either() {
    let server = TestServer::start("kit-no-notification").await;
    *server.app.notify.notification_sys.write() = None;
    assert_eq!(server.get("/api/v1/users").await.status, 503);
    let call = call_on(server.app, get("/api/v1/users"));
    assert!(call.signed().await.is_err());
    assert!(call.auth(policy::LIST_USERS_ADMIN_ACTION).await.is_err());
}

#[tokio::test]
async fn a_json_body_larger_than_its_limit_is_refused_by_its_declared_length() {
    let request = http::Request::builder().uri("/api/v1/config").header("content-length", "100").body(Body::from(vec![b'{'; 100])).unwrap();
    let mut call = call_on(fresh(), request);
    assert!(call.json_body::<serde_json::Value>(10).await.is_err());
}

#[tokio::test]
async fn the_form_of_an_sts_call_whose_body_breaks_off_is_refused_with_the_reason() {
    let chunks = vec![Err::<Bytes, std::io::Error>(std::io::Error::other("reset by peer"))];
    let request = http::Request::builder().method("POST").uri("/").header("content-type", "application/x-www-form-urlencoded").body(Body::from_stream(futures::stream::iter(chunks))).unwrap();
    let mut call = call_on(fresh(), request);
    let refused = call.sts_body().await.expect_err("a body that breaks off");
    assert!(!refused.to_string().contains("too large"), "{refused}");
}

#[tokio::test(start_paused = true)]
async fn a_pump_writes_nothing_for_an_item_its_encoder_has_no_chunk_for() {
    let (out, mut receiver) = StreamOut::channel();
    let (items, source) = mpsc::channel(4);
    items.send(b"skipped".to_vec()).await.unwrap();
    drop(items);
    pump(&out, &Ctx::background(), source, Duration::from_secs(1), |_: Frame<Vec<u8>>| None).await;
    drop(out);
    assert!(receiver.recv().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_the_request_body_ends_when_the_body_is_read_or_the_request_ends_even_if_the_operation_is_not_done() {
    for by_body in [true, false] {
        let (_finished, work) = gone_after_work();
        let (read, ctx) = (CancellationToken::new(), Ctx::background());
        let (read_end, ctx_end) = (read.clone(), ctx.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if by_body { read_end.cancel() } else { ctx_end.cancel() }
        });
        let reply = keepalive_response(work, ctx, Some(read)).await;
        let body = axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap();
        assert_eq!(body.as_ref(), b"  \x00payload", "by_body {by_body}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_call_on_a_node_that_has_no_notification_system_is_answered_after_the_authorization() {
    let server = TestServer::start("kit-bucket-not-ready").await;
    server.make_bucket("docs").await;
    *server.app.notify.notification_sys.write() = None;
    let reply = server.get("/api/v1/buckets/docs/replication/metrics").await;
    assert_eq!(reply.status, 503, "{}", reply.text());
    let unauthorized = server.send(server.call("GET", "/api/v1/buckets/docs/replication/metrics").as_user("rootaccesskey", "not-the-secret-123")).await;
    assert_eq!(unauthorized.status, 403, "a call that is not signed is refused before the readiness of the node shows");
}

fn handled_by(app: &'static AppState, content_length: &'static str) -> axum::Router {
    let handler = move |_call: AdminCall| -> futures::future::BoxFuture<'static, rest_kit::AdminResult> {
        async move {
            let mut reply = Response::new(Body::from("five!"));
            reply.headers_mut().insert("content-length", content_length.parse().unwrap());
            Ok(reply)
        }
        .boxed()
    };
    let mut table = RouteTable::new("/t");
    table.route(&[Method::GET], "/handled").native(rest_kit::native(app, "adminAPIHandlers.TestHandler", handler));
    table.into_router()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_native_handler_adds_the_standard_headers_and_audits_the_length_it_declared() {
    let app = TestServer::start("kit-native").await.app;
    for declared in ["5", "not a number"] {
        let reply = handled_by(app, declared).oneshot(get("/t/handled")).await.unwrap();
        assert_eq!(reply.headers()["server"], SRV_STORE_NAME);
        assert_eq!(reply.headers()["x-content-type-options"], "nosniff");
        assert_eq!(text(reply).await, (200, "five!".to_string()));
    }
}

#[tokio::test]
async fn a_body_that_cannot_be_read_is_refused_with_the_reason() {
    let chunks = vec![Err::<Bytes, std::io::Error>(std::io::Error::other("reset by peer"))];
    let request = http::Request::builder().method("PUT").uri("/api/v1/config").body(Body::from_stream(futures::stream::iter(chunks))).unwrap();
    let mut call = call_on(fresh(), request);
    let refused = call.body(1 << 20).await.err().expect("a body that breaks off");
    assert_eq!(text(refused.0).await.0, 400);
    let sts_request = http::Request::builder().method("POST").uri("/").header("content-type", "application/x-www-form-urlencoded").body(Body::from(vec![b'a'; usize::try_from(STS_REQUEST_BODY_LIMIT).unwrap() + 1])).unwrap();
    let mut sts_call = call_on(fresh(), sts_request);
    let too_large = sts_call.sts_read_form().await.err().expect("a form that is too large");
    assert_eq!(text(too_large.0).await.0, 400);
    let not_json = http::Request::builder().uri("/api/v1/config").body(Body::from("not json")).unwrap();
    let mut json_call = call_on(fresh(), not_json);
    let refused_json = json_call.json_body::<serde_json::Value>(1 << 20).await.err().expect("a body that is no JSON");
    assert_eq!(text(refused_json.0).await.0, 400);
}

#[test]
fn a_speed_test_that_could_not_run_carries_the_reason() {
    let result = failed_speed_test(anyhow!("the object layer is not there"));
    assert_eq!(result.error, "the object layer is not there");
    assert_eq!(result.uploads, 0);
}
