use super::{DEFAULT_TRANSPORT, ReqBody, RoundTripper, async_reader_body, body_reader, collect_response, empty_body, full_body, reqwest_request, round_trip_ctx, streamed_reply};
use bytes::Bytes;
use http::{Request, Response, StatusCode};
use http_body::Frame;
use http_body_util::{BodyExt, StreamBody};
use s3lite_ctx::Ctx;
use std::io;
use std::sync::Arc;
use tokio::io::AsyncReadExt;

struct Peer;

#[async_trait::async_trait]
impl RoundTripper for Peer {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.uri(), "https://storage.example/objects");
        let (head, body) = request.into_parts();
        let data = body.collect().await?.to_bytes();
        Ok(Response::builder()
            .status(StatusCode::ACCEPTED)
            .header("x-request-id", &head.headers["x-request-id"])
            .body(full_body(data))?)
    }
}

#[tokio::test]
async fn buffered_calls_and_reader_bodies_pass_through_the_shared_transport() {
    let peer: Arc<dyn RoundTripper> = Arc::new(Peer);
    let request = || Request::post("https://storage.example/objects").header("x-request-id", "batch-29");
    let response = round_trip_ctx(&peer, &Ctx::background(), request().body(Bytes::from_static(b"object")).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(response.headers()["x-request-id"], "batch-29");
    assert_eq!(response.body().as_ref(), b"object");

    let response = peer.round_trip_stream(request().body(async_reader_body(b"streamed object".as_slice())).unwrap()).await.unwrap();
    assert_eq!(response.body().as_ref(), b"streamed object");
    let response = peer.round_trip_streaming(request().body(empty_body()).unwrap()).await.unwrap();
    assert!(response.into_body().collect().await.unwrap().to_bytes().is_empty());

    let mut reader = body_reader(async_reader_body(b"streamed reply".as_slice()));
    let mut reply = Vec::new();
    reader.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, b"streamed reply");
}

#[tokio::test]
async fn a_body_read_error_keeps_its_io_cause_after_partial_data() {
    let frames = [Ok(Frame::data(Bytes::from_static(b"partial"))), Err(io::Error::from(io::ErrorKind::UnexpectedEof))];
    let response = Response::new(StreamBody::new(futures::stream::iter(frames)).boxed_unsync());
    let error = collect_response(response).await.unwrap_err();
    assert_eq!(error.to_string(), "net/http: read response body");
    assert_eq!(error.downcast_ref::<io::Error>().unwrap().kind(), io::ErrorKind::UnexpectedEof);
}

struct WaitingPeer;

#[async_trait::async_trait]
impl RoundTripper for WaitingPeer {
    async fn round_trip_streaming(&self, _: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn canceling_the_request_stops_waiting_for_the_peer() {
    let request = Request::get("https://storage.example/objects").body(Bytes::new()).unwrap();
    let ctx = Ctx::background();
    let reply = round_trip_ctx(&WaitingPeer, &ctx, request);
    tokio::pin!(reply);
    assert!(futures::poll!(&mut reply).is_pending());
    ctx.cancel_with_cause(Some(anyhow::anyhow!("object listing canceled")));
    assert_eq!(reply.await.unwrap_err().to_string(), "object listing canceled");
}

#[test]
fn the_reqwest_adapter_adds_a_length_only_for_a_known_nonempty_body() {
    use http::header::CONTENT_LENGTH;

    let request = || Request::put("https://storage.example/objects");
    let empty = reqwest_request(request().body(empty_body()).unwrap()).unwrap();
    assert!(!empty.headers().contains_key(CONTENT_LENGTH));
    assert_eq!(empty.body().unwrap().as_bytes(), Some(b"".as_slice()));

    let known = reqwest_request(request().body(full_body(Bytes::from_static(b"object"))).unwrap()).unwrap();
    assert_eq!(known.headers()[CONTENT_LENGTH], "6");
    let stream = || async_reader_body(b"multipart".as_slice());
    let streamed = reqwest_request(request().body(stream()).unwrap()).unwrap();
    assert!(!streamed.headers().contains_key(CONTENT_LENGTH));
    let declared = reqwest_request(request().header(CONTENT_LENGTH, "9").body(stream()).unwrap()).unwrap();
    assert_eq!(declared.headers()[CONTENT_LENGTH], "9");
}

#[tokio::test]
async fn invalid_transport_urls_fail_before_the_default_transport_connects() {
    for url in ["/objects", "ftp://storage.example/objects"] {
        let request = Request::get(url).body(empty_body()).unwrap();
        let error = DEFAULT_TRANSPORT.round_trip_streaming(request).await.unwrap_err();
        assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder(), "{url}: {error}");
    }
}

#[tokio::test]
async fn adapted_replies_keep_status_headers_and_stream_failures() {
    let reply = Response::builder().status(StatusCode::PARTIAL_CONTENT).header("x-request-id", "part-5")
        .body(reqwest::Body::from("object")).unwrap();
    let reply = collect_response(streamed_reply(reply.into())).await.unwrap();
    assert_eq!(reply.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.headers()["x-request-id"], "part-5");
    assert_eq!(reply.body().as_ref(), b"object");

    let interrupted = reqwest::Body::wrap_stream(futures::stream::iter([Err::<Bytes, _>(io::Error::from(io::ErrorKind::UnexpectedEof))]));
    let error = collect_response(streamed_reply(Response::new(interrupted).into())).await.unwrap_err();
    assert_eq!(error.to_string(), "net/http: read response body");
    assert!(error.chain().filter_map(|cause| cause.downcast_ref::<io::Error>()).any(|error| error.kind() == io::ErrorKind::UnexpectedEof));
}
