use super::{RawBody, capture};
use axum::body::Body;
use bytes::Bytes;
use http::header::CONTENT_LENGTH;
use http_body_util::BodyExt;

#[tokio::test]
async fn capture_replays_a_disconnect_after_partial_xml() {
    let partial = Bytes::from_static(b"<CORSConfiguration>");
    let body = Body::from_stream(futures::stream::iter([
        Ok(partial.clone()),
        Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "client disconnected")),
    ]));
    let request = http::Request::builder()
        .method(http::Method::PUT)
        .uri("/bucket?cors")
        .header(CONTENT_LENGTH, "64")
        .body(body)
        .unwrap();

    let request = capture(request).await;
    assert!(request.extensions().get::<RawBody>().is_none());
    let mut replay = request.into_body();
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), partial);
    let error = replay.frame().await.expect("the client disconnect reaches the S3 parser").unwrap_err();
    assert_eq!(error.to_string(), "client disconnected");
}
