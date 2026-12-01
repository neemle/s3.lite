use super::*;
use http::{Method, Request, Response, StatusCode};

struct BufferedPeer;

#[async_trait::async_trait]
impl ForwardTransport for BufferedPeer {
    async fn forward(&self, request: Request<Bytes>) -> Result<Response<Bytes>, Error> {
        assert_eq!(request.method(), Method::PUT);
        assert_eq!(request.uri(), "https://upstream.example/object");
        assert_eq!(request.headers()["host"], "public.example");
        assert_eq!(request.headers()["x-forwarded-proto"], "https");
        assert_eq!(request.body(), "part bytes");
        Ok(Response::builder()
            .status(StatusCode::CREATED)
            .header("etag", "\"peer-etag\"")
            .body(Bytes::from_static(b"created"))
            .unwrap())
    }
}

#[tokio::test]
async fn the_buffered_transport_receives_the_rewritten_request_and_returns_its_response() {
    let forwarder = Forwarder {
        pass_host: true,
        ..Default::default()
    }
    .with_transport(Arc::new(BufferedPeer));
    let mut request = Request::put("https://upstream.example/object")
        .header("host", "public.example")
        .body(Bytes::from_static(b"part bytes"))
        .unwrap();
    request.extensions_mut().insert(TlsInfo);

    let response = forwarder.serve_http(request).await;

    assert_eq!(response.status(), StatusCode::CREATED);
    assert_eq!(response.headers()["etag"], "\"peer-etag\"");
    assert_eq!(response.body(), "created");
}
