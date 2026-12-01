use crate::internal::http as x;

#[test]
fn legacy_headers_keep_their_values_when_neutral_spellings_are_absent() {
    use http::HeaderValue;

    let mut headers = http::HeaderMap::new();
    x::alias_request_headers(&mut headers);
    assert!(headers.is_empty());

    headers.insert(x::SRV_FORCE_CREATE, HeaderValue::from_static("false"));
    headers.insert("x-s3lite-force-delete", HeaderValue::from_static("true"));
    headers.insert(x::SRV_PEER_CALL, HeaderValue::from_static("node-3"));
    x::alias_request_headers(&mut headers);
    assert_eq!(headers[x::SRV_FORCE_CREATE], "false");
    assert!(!headers.contains_key("x-s3lite-force-create"));
    assert_eq!(headers[x::SRV_FORCE_DELETE], "true");
    assert_eq!(headers["x-s3lite-force-delete"], "true");
    assert_eq!(headers[x::SRV_PEER_CALL], "node-3");
}
