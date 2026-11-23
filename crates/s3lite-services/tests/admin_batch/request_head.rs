//! A request as plain data: where it points, who it claims to be and how it authenticates.
use ::http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use s3lite_notify::internal::event::target;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    AuthType, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;

fn head(method: &str, target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    ReqHead::new(&method, &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
}

#[test]
fn the_head_reads_the_target_the_host_and_the_query() {
    let request_head = head("GET", "/b/k?versionId=7&prefix=a%2Fb", &[("host", "s3.example:9000")]);
    assert_eq!((request_head.path(), request_head.raw_query(), request_head.host.as_str()), ("/b/k", "versionId=7&prefix=a%2Fb", "s3.example:9000"));
    assert_eq!((request_head.form().get_value("versionId"), request_head.form().get_value("prefix")), ("7".to_string(), "a/b".to_string()));
    let without_query = head("GET", "/b/k", &[("host", "h")]);
    assert_eq!((without_query.path(), without_query.raw_query()), ("/b/k", ""));
}

#[test]
fn the_host_comes_from_the_header_else_from_the_authority_of_the_uri() {
    assert_eq!(head("GET", "http://authority.example:9/b", &[]).host, "authority.example:9");
    assert_eq!(head("GET", "http://authority.example:9/b", &[("host", "")]).host, "authority.example:9");
    assert_eq!(head("GET", "/b", &[]).host, "");
}

#[test]
fn the_declared_length_is_read_from_the_header_and_can_be_replaced() {
    assert_eq!(head("PUT", "/b/k", &[("content-length", " 42 ")]).content_length, 42);
    assert_eq!(head("PUT", "/b/k", &[("content-length", "many")]).content_length, 0);
    assert_eq!(head("PUT", "/b/k", &[]).content_length, 0);
    assert_eq!(head("PUT", "/b/k", &[("content-length", "42")]).with_content_length(-1).content_length, -1);
}

#[test]
fn the_session_token_prefers_the_header() {
    let both = head("GET", "/?X-Amz-Security-Token=q", &[("x-amz-security-token", "h")]);
    assert_eq!(both.session_token(), "h");
    assert_eq!(head("GET", "/?X-Amz-Security-Token=q", &[]).session_token(), "q");
    assert_eq!(head("GET", "/", &[]).session_token(), "");
}

#[test]
fn headers_are_read_as_text_and_as_go_strings() {
    let request_head = head("GET", "/", &[("x-one", "1")]);
    assert_eq!(request_head.header("x-one"), "1");
    assert_eq!(request_head.header("x-two"), "");
    assert_eq!(request_head.value("x-one"), "1");
    assert_eq!(request_head.value("x-two"), "");
}

#[test]
fn the_source_address_is_the_peer_unless_a_trusted_forwarding_header_names_another() {
    assert_eq!(head("GET", "/", &[]).source_ip(), "10.1.2.3");
    assert_eq!(head("GET", "/", &[("x-forwarded-for", "203.0.113.9")]).source_ip(), "203.0.113.9");
}

#[test]
fn the_authorization_of_a_request_decides_how_it_authenticates() {
    let sha_v4 = "AWS4-HMAC-SHA256 Credential=a/b/c/d/aws4_request";
    let cases: Vec<(ReqHead, AuthType)> = vec![
        (head("GET", "/b", &[("authorization", "AWS key:signature")]), AuthTypeSignedV2),
        (head("GET", "/b?AWSAccessKeyId=key&Signature=s", &[]), AuthTypePresignedV2),
        (head("PUT", "/b/k", &[("authorization", sha_v4), ("x-amz-content-sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD")]), AuthTypeStreamingSigned),
        (head("PUT", "/b/k", &[("authorization", sha_v4), ("x-amz-content-sha256", "STREAMING-AWS4-HMAC-SHA256-PAYLOAD-TRAILER")]), AuthTypeStreamingSignedTrailer),
        (head("PUT", "/b/k", &[("authorization", sha_v4), ("x-amz-content-sha256", "STREAMING-UNSIGNED-PAYLOAD-TRAILER")]), AuthTypeStreamingUnsignedTrailer),
        (head("GET", "/b/k", &[("authorization", sha_v4)]), AuthTypeSigned),
        (head("GET", "/b/k?X-Amz-Credential=c", &[]), AuthTypePresigned),
        (head("GET", "/b/k", &[("authorization", "Bearer token")]), AuthTypeJWT),
        (head("POST", "/b", &[("content-type", "multipart/form-data; boundary=x")]), AuthTypePostPolicy),
        (head("GET", "/b", &[("content-type", "multipart/form-data")]), AuthTypeAnonymous),
        (head("POST", "/b", &[("content-type", "not a media type")]), AuthTypeAnonymous),
        (head("POST", "/?Action=AssumeRole", &[("content-type", "application/x-www-form-urlencoded")]), AuthTypeSTS),
        (head("GET", "/b/k", &[]), AuthTypeAnonymous),
        (head("GET", "/b/k", &[("authorization", "Unknown scheme")]), AuthTypeUnknown),
        (head("GET", "/b/k?broken=%zz", &[]), AuthTypeUnknown),
    ];
    for (index, (request_head, expected)) in cases.into_iter().enumerate() {
        assert_eq!(request_head.auth_type(), expected, "case {index}");
    }
}
