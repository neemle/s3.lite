use super::*;

fn head_with(headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &"/bucket/key".parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false)
}

#[test]
fn a_request_has_a_checksum_when_its_content_md5_decodes_or_a_checksum_header_parses() {
    assert!(validate_length_and_checksum(&head_with(&[("content-md5", "1B2M2Y8AsgTpgAmY7PhCfg==")])));
    assert!(!validate_length_and_checksum(&head_with(&[("content-md5", "%%% not base64")])));
    assert!(validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "AAAAAA==")])));
    assert!(!validate_length_and_checksum(&head_with(&[])), "no checksum at all");
    assert!(!validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "%%% not base64")])), "a checksum that does not parse");
}

#[tokio::test]
async fn the_lookup_of_the_node_asks_the_dns_cache() {
    let lookup = global_dns_cache_lookup_host().expect("a lookup");
    assert!(lookup(tokio_util::sync::CancellationToken::new(), "localhost".to_string()).await.is_ok());
}
