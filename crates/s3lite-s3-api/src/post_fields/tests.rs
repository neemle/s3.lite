use super::*;
use axum::body::Body;
use bytes::Bytes;
use http_body_util::BodyExt;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const BOUNDARY: &str = "q4boundary";

fn form_request(body: impl Into<Body>) -> hyper::Request<Body> {
    hyper::Request::builder()
        .method(http::Method::POST)
        .uri("/")
        .header(http::header::CONTENT_TYPE, format!("multipart/form-data; boundary={BOUNDARY}"))
        .body(body.into())
        .unwrap()
}

fn replay_with(fields: &[(&str, &str)]) -> hyper::Request<ReplayBody> {
    let mut map = HashMap::new();
    for (name, value) in fields {
        map.insert(name.to_string(), value.to_string());
    }
    let mut req = hyper::Request::new(Body::empty().boxed_unsync());
    req.extensions_mut().insert(FormFields(map));
    req
}

#[tokio::test]
async fn the_text_fields_before_the_file_are_captured_and_the_bytes_are_replayed() {
    let body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nphotos/cat.png\r\n\
         --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"Policy\"\r\n\r\n{{\"expiration\":\"2030\"}}\r\n\
         --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cat.png\"\r\nContent-Type: image/png\r\n\r\nhello\r\n\
         --{BOUNDARY}--\r\n"
    );
    let req = capture(form_request(body.clone()), BOUNDARY).await;
    let form = req.extensions().get::<FormFields>().expect("the fields are parked in the extensions");
    assert_eq!(form.0.get("key").map(String::as_str), Some("photos/cat.png"));
    assert_eq!(form.0.get("policy").map(String::as_str), Some("{\"expiration\":\"2030\"}"), "s3s keys the fields by lower-case name");
    assert!(!form.0.contains_key("Policy"));
    let replay = req.into_body().collect().await.expect("the replayed body").to_bytes();
    assert_eq!(replay, Bytes::from(body), "every byte of the form still reaches s3s");
}

#[tokio::test]
async fn a_key_containing_filename_does_not_hide_later_text_fields() {
    let tagging = "<Tagging><TagSet><Tag><Key>animal</Key><Value>cat</Value></Tag></TagSet></Tagging>";
    let before_tagging = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nphotos/filename=cat.png\r\n\
         --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"tagging\"\r\n\r\n"
    );
    let through_file_name = format!(
        "{tagging}\r\n--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cat.png\"\r\n"
    );
    let through_file_header = "Content-Type: image/png\r\n\r\n".to_string();
    let file_and_end = format!("file bytes\r\n--{BOUNDARY}--\r\n");
    let expected = format!("{before_tagging}{through_file_name}{through_file_header}{file_and_end}");
    let frames = [before_tagging, through_file_name, through_file_header, file_and_end];
    let read = Arc::new(AtomicUsize::new(0));
    let observed = read.clone();
    let stream = futures::stream::iter(frames.into_iter().map(|frame| Ok::<_, Infallible>(Bytes::from(frame)))).inspect(move |_| {
        observed.fetch_add(1, Ordering::Relaxed);
    });

    let request = capture(form_request(Body::from_stream(stream)), BOUNDARY).await;

    let fields = &request.extensions().get::<FormFields>().unwrap().0;
    assert_eq!(fields.get("key").map(String::as_str), Some("photos/filename=cat.png"));
    assert_eq!(fields.get("tagging").map(String::as_str), Some(tagging));
    assert_eq!(read.load(Ordering::Relaxed), 3, "capture must stop before the file data");
    assert_eq!(request.into_body().collect().await.unwrap().to_bytes(), Bytes::from(expected));
}

#[tokio::test]
async fn a_post_form_can_carry_multiline_tagging_xml() {
    let tagging = "<Tagging>\r\n  <TagSet>\r\n    <Tag><Key>area</Key><Value>records</Value></Tag>\r\n  </TagSet>\r\n</Tagging>";
    let body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"tagging\"\r\n\r\n{tagging}\r\n\
         --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"archive.txt\"\r\n\r\nrecords\r\n\
         --{BOUNDARY}--\r\n"
    );
    let request = capture(form_request(body), BOUNDARY).await;
    let xml = &request.extensions().get::<FormFields>().unwrap().0["tagging"];
    let tags = s3lite_services::s3_client::pkg::tags::parse_object_xml(std::io::Cursor::new(xml.as_bytes())).unwrap();

    assert_eq!(tags.string(), "area=records");
    assert!(!has_control_character(&request), "valid tagging XML can contain line breaks");
}

#[tokio::test]
async fn a_form_that_starts_with_the_file_has_no_text_fields() {
    let body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cat.png\"\r\nContent-Type: image/png\r\n\r\nhello\r\n--{BOUNDARY}--\r\n"
    );
    let req = capture(form_request(body.clone()), BOUNDARY).await;
    let form = req.extensions().get::<FormFields>().expect("the fields are parked in the extensions");
    assert!(form.0.is_empty(), "the file is the last part: nothing after it is a field: {:?}", form.0);
    assert_eq!(req.into_body().collect().await.expect("the replayed body").to_bytes(), Bytes::from(body));
}

#[tokio::test]
async fn a_part_without_a_name_is_skipped_and_the_named_field_after_it_is_kept() {
    let body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data\r\n\r\nnobody\r\n\
         --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\ncat.png\r\n--{BOUNDARY}--\r\n"
    );
    let req = capture(form_request(body.clone()), BOUNDARY).await;
    let form = req.extensions().get::<FormFields>().expect("the fields are parked in the extensions");
    assert_eq!(form.0.get("key").map(String::as_str), Some("cat.png"));
    assert_eq!(form.0.len(), 1);
    assert_eq!(req.into_body().collect().await.expect("the replayed body").to_bytes(), Bytes::from(body));
}

#[tokio::test]
async fn a_field_that_never_ends_is_not_captured_but_its_bytes_are_still_replayed() {
    let value = "a".repeat(HEAD_LIMIT + 4096);
    let body = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n{value}");
    let req = capture(form_request(body.clone()), BOUNDARY).await;
    let form = req.extensions().get::<FormFields>().expect("the fields are parked in the extensions");
    assert!(form.0.is_empty(), "the head stops at the limit and the field has no end: {:?}", form.0);
    assert_eq!(req.into_body().collect().await.expect("the replayed body").to_bytes(), Bytes::from(body), "the limit must not drop bytes");
}

#[tokio::test]
async fn a_form_without_a_closing_boundary_reaches_the_parser_with_its_original_bytes() {
    let body = format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nphotos/archive.png");

    let request = capture(form_request(body.clone()), BOUNDARY).await;

    assert!(request.extensions().get::<FormFields>().unwrap().0.is_empty());
    assert_eq!(request.into_body().collect().await.unwrap().to_bytes(), Bytes::from(body));
}

#[tokio::test]
async fn a_trailer_on_an_incomplete_form_is_preserved_without_becoming_form_data() {
    let content = Bytes::from(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\nphotos/archive.png"));
    let trailers = crate::doubles_tests::headers(&[("x-amz-checksum-crc32", "jOe5Ig==")]);
    let frames = [Ok::<_, Infallible>(Frame::data(content.clone())), Ok(Frame::trailers(trailers.clone()))];
    let body = Body::new(http_body_util::StreamBody::new(futures::stream::iter(frames)));

    let request = capture(form_request(body), BOUNDARY).await;

    assert!(request.extensions().get::<FormFields>().unwrap().0.is_empty());
    let replay = request.into_body().collect().await.unwrap();
    assert_eq!(replay.trailers(), Some(&trailers));
    assert_eq!(replay.to_bytes(), content);
}

#[tokio::test]
async fn a_body_that_fails_before_the_file_part_is_replayed_with_the_same_error() {
    let partial = Bytes::from(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"key\""));
    let body = Body::from_stream(futures::stream::iter([
        Ok(partial.clone()),
        Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "client disconnected")),
    ]));
    let req = capture(form_request(body), BOUNDARY).await;
    let form = req.extensions().get::<FormFields>().expect("the fields are parked in the extensions");
    assert!(form.0.is_empty());
    let mut replay = req.into_body();
    assert_eq!(replay.frame().await.unwrap().unwrap().into_data().unwrap(), partial);
    let error = replay.frame().await.expect("the client disconnect reaches the S3 parser").unwrap_err();
    assert_eq!(error.to_string(), "client disconnected");
}

#[test]
fn only_a_post_form_has_a_boundary() {
    let post = hyper::Request::builder()
        .method(http::Method::POST)
        .header(http::header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(())
        .unwrap();
    assert_eq!(boundary_of(&post).as_deref(), Some("x"));

    let spaced = hyper::Request::builder()
        .method(http::Method::POST)
        .header(http::header::CONTENT_TYPE, "MultiPart/Form-Data; boundary=x")
        .body(())
        .unwrap();
    assert_eq!(boundary_of(&spaced).as_deref(), Some("x"), "the type is matched case-insensitively");

    let put = hyper::Request::builder()
        .method(http::Method::PUT)
        .header(http::header::CONTENT_TYPE, "multipart/form-data; boundary=x")
        .body(())
        .unwrap();
    assert_eq!(boundary_of(&put), None, "a PUT of an object is not a form");

    let xml = hyper::Request::builder()
        .method(http::Method::POST)
        .header(http::header::CONTENT_TYPE, "application/xml")
        .body(())
        .unwrap();
    assert_eq!(boundary_of(&xml), None, "a POST of an XML body is not a form");

    let quiet = hyper::Request::builder().method(http::Method::POST).body(()).unwrap();
    assert_eq!(boundary_of(&quiet), None, "a request without a content type");

    let raw = http::HeaderValue::from_bytes(b"multipart/form-data; boundary=\xff").unwrap();
    let not_utf8 = hyper::Request::builder().method(http::Method::POST).header(http::header::CONTENT_TYPE, raw).body(()).unwrap();
    assert_eq!(boundary_of(&not_utf8), None, "a content type that is not UTF-8");

    let missing = hyper::Request::builder()
        .method(http::Method::POST)
        .header(http::header::CONTENT_TYPE, "multipart/form-data")
        .body(())
        .unwrap();
    assert_eq!(boundary_of(&missing), None, "the boundary parameter is missing");
}

#[test]
fn a_control_character_of_a_field_is_reported_but_a_tab_is_not() {
    assert!(has_control_character(&replay_with(&[("policy", "a\u{1}b")])));
    assert!(has_control_character(&replay_with(&[("key", "line\n")])));
    assert!(has_control_character(&replay_with(&[("tagging", "<Tagging>\u{1}</Tagging>")])));
    assert!(!has_control_character(&replay_with(&[("key", "a\tb"), ("policy", "plain")])));
    assert!(!has_control_character(&replay_with(&[])));
    assert!(!has_control_character(&hyper::Request::new(Body::empty().boxed_unsync())), "a request that never reached the form parser");
}
