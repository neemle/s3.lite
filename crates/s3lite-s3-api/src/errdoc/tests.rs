use super::*;

#[test]
fn the_identity_of_a_document_is_added_once() {
    let doc = "<Error><Code>AccessDenied</Code><Message>no</Message></Error>";
    let extra = identity_elements(doc, ("/b/k", "17", "node"));
    let patched = insert_before_end(doc, &extra);
    assert_eq!(
        patched,
        "<Error><Code>AccessDenied</Code><Message>no</Message><Resource>/b/k</Resource><RequestId>17</RequestId><HostId>node</HostId></Error>"
    );
    assert_eq!(identity_elements(&patched, ("/b/k", "18", "node")), "", "a document that has them keeps them");
}

#[test]
fn an_empty_host_id_and_a_text_that_is_no_document() {
    assert_eq!(identity_elements("", ("", "9", "")), "<RequestId>9</RequestId>");
    assert_eq!(insert_before_end("plain", "<RequestId>1</RequestId>"), "plain");
}

#[test]
fn a_control_character_of_a_path_is_dropped() {
    assert_eq!(escape("/b/\u{1}k\u{7f}"), "/b/k");
    assert_eq!(escape("a\tb"), "a\tb");
}

#[test]
fn markup_in_a_message_is_escaped() {
    let response = xml_response(StatusCode::BAD_REQUEST, "InvalidRequest", "a <b> & \"c\"", "");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(response.headers().get(header::CONTENT_TYPE).unwrap(), "application/xml");
    assert_eq!(escape("a <b> & \"c\""), "a &lt;b&gt; &amp; &quot;c&quot;");
}

#[tokio::test]
async fn table_error_documents_use_the_table_status_and_message() {
    use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NO_SUCH_BUCKET};

    for (code, status, document) in [
        (ERR_ACCESS_DENIED, StatusCode::FORBIDDEN,
            "<Error><Code>AccessDenied</Code><Message>Access Denied.</Message></Error>"),
        (ERR_NO_SUCH_BUCKET, StatusCode::NOT_FOUND,
            "<Error><Code>NoSuchBucket</Code><Message>The specified bucket does not exist</Message></Error>"),
    ] {
        let response = of_code(code);
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/xml");
        assert!(is_document(&response));
        let body = axum::body::to_bytes(response.into_body(), DOCUMENT_LIMIT as usize).await.unwrap();
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{document}"),
        );
    }
}

#[tokio::test]
async fn error_document_escapes_the_note_and_includes_the_supplied_identity() {
    use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;

    let identity = identity_elements("", ("/bucket/monthly&annual", "request-42", "node-1"));
    let response = code_document(ERR_ACCESS_DENIED, Some("role 'reader' lacks <List>"), &identity);
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), DOCUMENT_LIMIT as usize).await.unwrap();
    assert_eq!(
        std::str::from_utf8(&body).unwrap(),
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<Error><Code>AccessDenied</Code><Message>Access Denied. (role &apos;reader&apos; lacks &lt;List&gt;)</Message>",
            "<Resource>/bucket/monthly&amp;annual</Resource><RequestId>request-42</RequestId><HostId>node-1</HostId></Error>",
        ),
    );
}

fn response_with(status: StatusCode, content_type: Option<HeaderValue>, body: Body) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    if let Some(content_type) = content_type {
        response.headers_mut().insert(header::CONTENT_TYPE, content_type);
    }
    response
}

#[test]
fn document_detection_requires_an_error_status_and_the_xml_content_type() {
    let xml = HeaderValue::from_static("application/xml; charset=utf-8");
    for (status, content_type, expected) in [
        (StatusCode::BAD_REQUEST, Some(xml.clone()), true),
        (StatusCode::OK, Some(xml.clone()), false),
        (StatusCode::TEMPORARY_REDIRECT, Some(xml), false),
        (StatusCode::FORBIDDEN, None, false),
        (StatusCode::FORBIDDEN, Some(HeaderValue::from_static("text/plain")), false),
        (StatusCode::FORBIDDEN, Some(HeaderValue::from_bytes(b"application/xml\x80").unwrap()), false),
    ] {
        let response = response_with(status, content_type, Body::from("<Error/>"));
        assert_eq!(is_document(&response), expected, "{status}");
    }
}

#[test]
fn document_detection_accepts_the_exact_size_limit_and_excludes_streams() {
    let xml = HeaderValue::from_static("application/xml");
    let limit = DOCUMENT_LIMIT as usize;
    for (length, expected) in [(0, false), (1, true), (limit, true), (limit + 1, false)] {
        let response = response_with(StatusCode::BAD_REQUEST, Some(xml.clone()), Body::from(vec![b' '; length]));
        assert_eq!(is_document(&response), expected, "body has {length} bytes");
    }
    let stream = futures::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"<Error/>"))]);
    let response = response_with(StatusCode::BAD_REQUEST, Some(xml), Body::from_stream(stream));
    assert!(!is_document(&response));
}
