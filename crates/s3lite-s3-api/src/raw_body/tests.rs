use super::{LIMIT, RawBody, capture, wants};
use axum::body::Body;
use bytes::Bytes;
use http::{Method, Request, header::{CONTENT_ENCODING, CONTENT_LENGTH, TRANSFER_ENCODING}};
use http_body_util::BodyExt;
use std::convert::Infallible;

#[test]
fn plain_cors_and_lifecycle_puts_with_known_lengths_are_captured() {
    for uri in ["/bucket?cors", "/bucket?lifecycle="] {
        let request = Request::builder().method(Method::PUT).uri(uri).header(CONTENT_LENGTH, LIMIT).body(()).unwrap();
        assert!(wants(&request), "{uri}");
    }

    let request = Request::builder().method(Method::GET).uri("/bucket?cors").body(()).unwrap();
    assert!(!wants(&request));
}

#[test]
fn documents_without_a_bounded_wire_length_are_left_to_the_parser() {
    let oversized = Request::builder()
        .method(Method::PUT).uri("/bucket?lifecycle")
        .header(CONTENT_LENGTH, LIMIT + 1).body(()).unwrap();
    assert!(!wants(&oversized));

    let chunked = Request::builder()
        .method(Method::PUT).uri("/bucket?cors")
        .header(TRANSFER_ENCODING, "chunked").body(()).unwrap();
    assert!(!wants(&chunked));

    let invalid_length = Request::builder()
        .method(Method::PUT).uri("/bucket?cors")
        .header(CONTENT_LENGTH, "unknown").body(()).unwrap();
    assert!(!wants(&invalid_length));

    let non_ascii_length = Request::builder()
        .method(Method::PUT).uri("/bucket?cors")
        .header(CONTENT_LENGTH, http::HeaderValue::from_bytes(&[0xa0]).unwrap()).body(()).unwrap();
    assert!(!wants(&non_ascii_length));
}

#[test]
fn aws_chunked_payloads_are_left_for_the_parser_to_decode() {
    for (name, value) in [
        ("x-amz-content-sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD"),
        (CONTENT_ENCODING.as_str(), "aws-chunked"),
    ] {
        let request = Request::builder()
            .method(Method::PUT).uri("/bucket?lifecycle")
            .header(name, value).header(CONTENT_LENGTH, "512").body(()).unwrap();
        assert!(!wants(&request), "{name}");
    }
}

#[tokio::test]
async fn capture_stashes_the_original_xml_and_replays_every_fragment() {
    let first = Bytes::from_static(b"<CORSConfiguration><CORSRule><AllowedOrigin>https://app.example");
    let second = Bytes::from_static(b"</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>");
    let body = Body::from_stream(futures::stream::iter([Ok::<_, Infallible>(first.clone()), Ok(second.clone())]));
    let request = Request::builder().method(Method::PUT).uri("/bucket?cors")
        .header(CONTENT_LENGTH, first.len() + second.len()).body(body).unwrap();

    assert!(wants(&request));
    let request = capture(request).await;
    let raw = request.extensions().get::<RawBody>().expect("the digest checker needs the original document");
    assert_eq!(raw.0.as_ref(), [first.as_ref(), second.as_ref()].concat());
    let mut replay = request.into_body();
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), first);
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), second);
    assert!(replay.frame().await.is_none());
}

#[tokio::test]
async fn capture_keeps_the_http2_trailers_after_the_document_bytes() {
    use hyper::body::Frame;
    use http_body_util::StreamBody;

    let xml = Bytes::from_static(b"<Retention><Mode>GOVERNANCE</Mode></Retention>");
    let mut trailers = http::HeaderMap::new();
    let checksum = s3lite_services::internal::hash::new_checksum_from_data(
        s3lite_services::internal::hash::CHECKSUM_CRC32,
        &xml,
    ).unwrap();
    trailers.insert("x-amz-checksum-crc32", checksum.encoded.parse().unwrap());
    let body = Body::new(StreamBody::new(futures::stream::iter([
        Ok::<_, Infallible>(Frame::data(xml.clone())),
        Ok(Frame::trailers(trailers.clone())),
    ])));
    let request = Request::put("/bucket/object?retention")
        .version(http::Version::HTTP_2)
        .header(CONTENT_LENGTH, xml.len())
        .header("trailer", "x-amz-checksum-crc32")
        .body(body)
        .unwrap();

    assert!(wants(&request));
    let request = capture(request).await;

    assert_eq!(request.extensions().get::<RawBody>().unwrap().0, xml);
    let mut replay = request.into_body();
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), xml);
    assert_eq!(replay.frame().await.unwrap().unwrap().into_trailers().unwrap(), trailers);
    assert!(replay.frame().await.is_none());
}

#[tokio::test]
async fn capture_replays_truncated_xml_without_marking_it_complete() {
    let partial = Bytes::from_static(b"<CORSConfiguration>");
    let request = Request::builder()
        .method(Method::PUT)
        .uri("/bucket?cors")
        .header(CONTENT_LENGTH, partial.len() + 20)
        .body(Body::from(partial.clone()))
        .unwrap();

    let request = capture(request).await;

    assert!(request.extensions().get::<RawBody>().is_none());
    let mut replay = request.into_body();
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), partial);
    assert!(replay.frame().await.is_none());
}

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
