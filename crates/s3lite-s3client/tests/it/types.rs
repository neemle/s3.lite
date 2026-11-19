//! Public data types: option headers, checksum types, URL helpers and the XML helpers.
use s3lite_s3client::*;

fn first(hash_map: &std::collections::HashMap<String, Vec<String>>, key: &str) -> Option<String> {
    hash_map.get(key).and_then(|value| value.first()).cloned()
}

#[test]
fn put_options_default_header_is_just_the_content_type() {
    let header = PutObjectOptions::default().header();
    assert_eq!(header.len(), 1);
    assert_eq!(first(&header, "Content-Type").unwrap(), "application/octet-stream");
}

#[test]
fn user_metadata_is_prefixed_unless_it_is_a_known_header() {
    let mut put_object_options = PutObjectOptions::default();
    for k in ["Color", "x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-server-side-encryption-aws-kms-key-id", "x-amz-storage-class", "X-Minio-Internal", "content-type", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "x-amz-object-lock-mode", "x-amz-object-lock-retain-until-date", "x-amz-website-redirect-location", "Content-Disposition", "content-language", "content-encoding"] {
        put_object_options.user_metadata.insert(k.to_string(), "v".to_string());
    }
    let header = put_object_options.header();
    assert_eq!(first(&header, "X-Amz-Meta-Color").unwrap(), "v");
    for plain in ["x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-storage-class", "X-Minio-Internal", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "Content-Disposition"] {
        assert!(header.contains_key(plain), "{plain} passes through unprefixed");
    }
    assert!(!header.contains_key("X-Amz-Meta-x-amz-meta-already"));
    // content-type from the metadata overrides nothing silently: the map holds both spellings
    assert!(header.contains_key("content-type"));
}

#[test]
fn url_helpers_handle_ports_and_ipv6() {
    let url = URL { scheme: "https".into(), host: "[::1]:9000".into(), path: "/p".into(), raw_query: "a=b".into() };
    assert_eq!((url.hostname().as_str(), url.port().as_str()), ("::1", "9000"));
    assert_eq!(url.string(), "https://[::1]:9000/p?a=b");
    let bare = URL { host: "example.com".into(), ..Default::default() };
    assert_eq!((bare.hostname().as_str(), bare.port().as_str()), ("example.com", ""));
    assert_eq!(bare.string(), "example.com");
    let ipv6_no_port = URL { host: "[::1]".into(), ..Default::default() };
    assert_eq!((ipv6_no_port.hostname().as_str(), ipv6_no_port.port().as_str()), ("::1", ""));
    let odd = URL { host: "host:abc".into(), ..Default::default() };
    assert_eq!((odd.hostname().as_str(), odd.port().as_str()), ("host:abc", ""));
    // unparsable urls convert to a placeholder instead of panicking
    assert_eq!(URL { host: "bad host".into(), scheme: "http".into(), ..Default::default() }.to_std_url().host_str(), Some("invalid.invalid"));
}

#[test]
fn error_response_is_a_std_error() {
    let error_response = ErrorResponse { code: "C".into(), message: "m".into(), ..Default::default() };
    let boxed: Box<dyn std::error::Error> = Box::new(error_response.clone());
    assert_eq!(boxed.to_string(), "m");
    let from_xml: ErrorResponse = quick_xml::de::from_str("<Error><Code>X</Code><Message>y</Message><RequestId>r</RequestId><HostId>h</HostId><Region>g</Region></Error>").unwrap();
    assert_eq!((from_xml.code.as_str(), from_xml.request_id.as_str(), from_xml.host_id.as_str(), from_xml.region.as_str()), ("X", "r", "h", "g"));
}
