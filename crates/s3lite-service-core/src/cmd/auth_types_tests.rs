use super::*;

#[test]
fn a_presigned_request_exposes_its_path_host_and_session_token() {
    let uri: Uri = "https://storage.example.test/records/report%202026?X-Amz-Credential=backup&X-Amz-Security-Token=signature%2Btoken".parse().unwrap();
    let head = ReqHead::new(&Method::GET, &uri, &HeaderMap::new(), "192.0.2.10:8080", true);
    assert_eq!(head.host, "storage.example.test");
    assert_eq!(head.path(), "/records/report%202026");
    assert_eq!(head.url.path, "/records/report 2026");
    assert_eq!(head.raw_query(), uri.query().unwrap());
    assert_eq!(head.auth_type(), AuthType::AuthTypePresigned);
    assert_eq!(head.session_token(), "signature+token");
    assert_eq!(get_session_token(&head), "signature+token");
}

#[test]
fn the_session_header_takes_precedence_and_a_malformed_query_is_unknown_auth() {
    let mut headers = HeaderMap::new();
    headers.insert("host", "backup.example.test".parse().unwrap());
    headers.insert("content-length", "4".parse().unwrap());
    headers.insert("x-amz-security-token", "session-header".parse().unwrap());
    let uri = "/records/log?X-Amz-Security-Token=session-query&prefix=%zz"
        .parse()
        .unwrap();
    let head = ReqHead::new(&Method::PUT, &uri, &headers, "[2001:db8::1]:9000", false);
    assert_eq!(head.auth_type(), AuthType::AuthTypeUnknown);
    assert_eq!(head.header("missing-header"), "");
    assert_eq!(head.header("host"), "backup.example.test");
    assert_eq!(head.host, "backup.example.test");
    assert_eq!(head.raw_query(), uri.query().unwrap());
    assert_eq!(head.session_token(), "session-header");
    assert_eq!(get_session_token(&head), "session-header");
    assert_eq!(head.content_length, 4);
    assert_eq!(head.with_content_length(-1).content_length, -1);
}

#[test]
fn source_logging_uses_the_request_specific_proxy_policy() {
    let (direct_only, error) = SourceTrust::lookup("off");
    assert!(error.is_none());
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", "203.0.113.19".parse().unwrap());
    let head = ReqHead::new(&Method::GET, &Uri::from_static("/"), &headers, "192.0.2.10:8080", false)
        .with_source_trust(std::sync::Arc::new(direct_only));
    assert_eq!(head.source_ip(), "192.0.2.10");
    assert_eq!(head.path(), "/");
    assert_eq!(head.raw_query(), "");
    assert_eq!(head.auth_type(), AuthType::AuthTypeAnonymous);
}

#[test]
fn browser_uploads_use_post_policy_only_for_multipart_post_requests() {
    let bucket = Uri::from_static("/records");
    let mut headers = HeaderMap::new();
    headers.insert("content-type", "multipart/form-data; boundary=upload".parse().unwrap());
    let request = |method| ReqHead::new(method, &bucket, &headers, "192.0.2.10:8080", true);
    assert_eq!(request(&Method::POST).auth_type(), AuthType::AuthTypePostPolicy);
    assert_eq!(request(&Method::PUT).auth_type(), AuthType::AuthTypeAnonymous);

    headers.insert("content-type", "application/xml".parse().unwrap());
    let object = ReqHead::new(&Method::PUT, &bucket, &headers, "192.0.2.10:8080", true);
    assert_eq!(object.auth_type(), AuthType::AuthTypeAnonymous);
}

#[test]
fn the_aws4_header_is_classified_as_a_version_four_signature() {
    let uri = Uri::from_static("/records/archive");
    let mut headers = HeaderMap::new();
    headers.insert("authorization", "AWS4-HMAC-SHA256 Credential=backup/20261130/us-east-1/s3/aws4_request, SignedHeaders=host, Signature=1234".parse().unwrap());
    let head = ReqHead::new(&Method::GET, &uri, &headers, "192.0.2.10:8080", true);
    assert_eq!(head.auth_type(), AuthType::AuthTypeSigned);
}

#[test]
fn a_request_in_authority_form_retains_the_host_when_there_is_no_path() {
    let authority: Uri = "storage.example.test:443".parse().unwrap();
    assert!(authority.path_and_query().is_none());
    let head = ReqHead::new(&Method::CONNECT, &authority, &HeaderMap::new(), "192.0.2.10:8080", true);
    assert_eq!(head.host, "storage.example.test:443");
    assert_eq!(head.path(), "/");

    let mut headers = HeaderMap::new();
    headers.insert("host", "".parse().unwrap());
    let absolute = Uri::from_static("http://storage.example.test:9000/records");
    let head = ReqHead::new(&Method::GET, &absolute, &headers, "192.0.2.10:8080", false);
    assert_eq!(head.host, "storage.example.test:9000");
    assert_eq!(head.path(), "/records");
}
