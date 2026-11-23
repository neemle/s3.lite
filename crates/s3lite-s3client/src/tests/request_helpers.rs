//! Error responses, request metadata and object info decoding.
use crate::request::{ReqMeta, expiry_date_of, resp_to_error, to_object_info};
use base64::Engine as _;
use super::utc;
use s3lite_time::Timestamp;

#[test]
fn error_responses_are_built_from_documents_statuses_and_headers() {
    let headers = |pairs: &[(&str, &str)]| {
        let mut map = reqwest::header::HeaderMap::new();
        for (name, value) in pairs {
            map.insert(reqwest::header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        map
    };
    // an S3 error document wins over the status; the headers only fill what it leaves empty
    let document = b"<Error><Code>NoSuchKey</Code><Message>gone</Message><BucketName>b</BucketName><Key>k</Key><RequestId>r</RequestId><HostId>h</HostId><Region>eu</Region></Error>";
    let response = resp_to_error(404, &headers(&[("server", "S3")]), document, "bucket", "object");
    assert_eq!((response.code.as_str(), response.message.as_str(), response.key.as_str(), response.region.as_str(), response.server.as_str()), ("NoSuchKey", "gone", "k", "eu", "S3"));
    let from_headers = resp_to_error(500, &headers(&[("x-amz-request-id", "req"), ("x-amz-id-2", "host"), ("x-amz-bucket-region", "us-west-2")]), b"<Error><Code>X</Code></Error>", "b", "o");
    assert_eq!((from_headers.request_id.as_str(), from_headers.host_id.as_str(), from_headers.region.as_str()), ("req", "host", "us-west-2"));
    // the s3.lite error headers replace code and description
    let replaced = resp_to_error(400, &headers(&[("x-minio-error-code", "Custom"), ("x-minio-error-desc", "\"described\"")]), b"", "b", "o");
    assert_eq!((replaced.code.as_str(), replaced.message.as_str()), ("Custom", "described"));
    // a region mismatch names the region the server expects
    let mismatch = resp_to_error(400, &headers(&[("x-amz-bucket-region", "eu-west-1")]), b"<Error><Code>InvalidRegion</Code></Error>", "b", "o");
    assert_eq!(mismatch.message, "Region does not match, expecting region 'eu-west-1'.");
    // statuses without a document
    for (status, object, code, key) in [(404, "", "NoSuchBucket", ""), (404, "o", "NoSuchKey", "o"), (403, "o", "AccessDenied", "o"), (409, "", "Conflict", ""), (412, "o", "PreconditionFailed", "o"), (405, "o", "MethodNotAllowed", "o")] {
        let response = resp_to_error(status, &headers(&[]), b"not xml", "bucket", object);
        assert_eq!((response.code.as_str(), response.key.as_str(), response.bucket_name.as_str()), (code, key, "bucket"), "status {status}");
    }
    let teapot = resp_to_error(418, &headers(&[]), b"", "b", "o");
    assert_eq!((teapot.code.as_str(), teapot.message.as_str()), ("418 I'm a teapot", "418 I'm a teapot"));
    let with_body = resp_to_error(502, &headers(&[]), b"upstream down", "b", "o");
    assert_eq!((with_body.code.as_str(), with_body.message.as_str()), ("502 Bad Gateway", "upstream down"));
    let long = resp_to_error(502, &headers(&[]), "x".repeat(3000).as_bytes(), "b", "o");
    assert_eq!(long.message.len(), 1024 + 3);
    assert!(long.message.ends_with("..."));
    // the xml error document must be an Error element
    assert_eq!(resp_to_error(500, &headers(&[]), b"<Other/>", "b", "o").code, "500 Internal Server Error");
}

#[test]
fn request_meta_and_object_info_corners() {
    let meta = ReqMeta::new("b", "o").header("X-A", "1").header_time("X-T", &Timestamp::default()).header_time("X-T2", &utc("2024-01-02T03:04:05Z"));
    assert!(meta.headers.iter().all(|(name, _)| name != "X-T"));
    assert!(meta.headers.iter().any(|(name, value)| name == "X-T2" && value == "2024-01-02T03:04:05Z"));
    let mut map = std::collections::HashMap::new();
    map.insert("X-A".to_string(), vec!["2".to_string(), "3".to_string()]);
    let replaced = meta.header_map(&map);
    assert_eq!(replaced.headers.iter().filter(|(name, _)| name == "X-A").count(), 2);

    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("content-length", "x".parse().unwrap());
    assert!(to_object_info("b", "o", &headers).unwrap_err().to_string().contains("Content-Length is not an integer"));
    let mut tagged = reqwest::header::HeaderMap::new();
    tagged.insert("x-amz-tagging", "a=1&a=2".parse().unwrap());
    tagged.insert("x-amz-meta-first", "1".parse().unwrap());
    tagged.append("x-amz-meta-first", "2".parse().unwrap());
    tagged.insert("x-amz-expiration", "expiry-date=\"Fri, 21 Dec 2012 00:00:00 GMT\", rule-id=\"r\"".parse().unwrap());
    let info = to_object_info("b", "o", &tagged).unwrap();
    assert!(info.user_tags.is_empty(), "invalid tags are dropped");
    assert_eq!(info.user_metadata["First"], "1");
    assert_eq!(info.expiration, utc("2012-12-21T00:00:00Z"));
    assert!(expiry_date_of("rule-id=\"r\"").is_zero());
    assert!(expiry_date_of("expiry-date=\"unterminated").is_zero());
}
