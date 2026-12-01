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
async fn a_large_upstream_xml_error_is_relayed_without_rewriting_its_body() {
    let state = Box::leak(Box::new(s3lite_services::cmd::AppState::new()));
    let request = http::Request::get("/bucket/key").body(Body::empty()).unwrap();
    let call = Call::begin(state, &request);
    let xml = format!("<Error><Code>InternalError</Code><Message>{}</Message></Error>", "x".repeat(DOCUMENT_LIMIT as usize));
    let response = Response::builder()
        .status(StatusCode::BAD_GATEWAY)
        .header(header::CONTENT_TYPE, "application/xml")
        .header(header::CONTENT_LENGTH, xml.len())
        .body(Body::from(xml.clone()))
        .unwrap();

    let forwarded = complete(&call, response).await;

    assert_eq!(forwarded.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(forwarded.headers()[header::CONTENT_LENGTH], xml.len().to_string());
    let body = axum::body::to_bytes(forwarded.into_body(), xml.len()).await.unwrap();
    assert_eq!(&body[..], xml.as_bytes());
}

#[test]
fn a_head_error_with_an_empty_body_has_no_xml_to_complete() {
    let response = http::Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "application/xml")
        .body(Body::empty())
        .unwrap();

    assert!(!is_document(&response));
}
