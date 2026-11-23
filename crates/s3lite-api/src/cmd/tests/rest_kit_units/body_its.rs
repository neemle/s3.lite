use crate::cmd::*;
use crate::cmd::tests::server::TestServer;
use crate::cmd::rest_kit::routes::{Claim, RouteReq, RouteTable};
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::{
    AdminCall, Frame, RestReq, StreamKind, StreamOut, json_line, keepalive_response, ok_json_line,
    pump, stream_reply,
};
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
use crate::cmd::tests::rest_kit_units::call_its::{call_on, fresh, get, gone_after_work, text};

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
