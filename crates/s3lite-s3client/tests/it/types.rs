//! Public data types: option headers, checksum types, URL helpers and the XML helpers.
use s3lite_s3client::xml;
use s3lite_s3client::*;

fn first(h: &std::collections::HashMap<String, Vec<String>>, key: &str) -> Option<String> {
    h.get(key).and_then(|v| v.first()).cloned()
}

#[test]
fn put_options_default_header_is_just_the_content_type() {
    let h = PutObjectOptions::default().header();
    assert_eq!(h.len(), 1);
    assert_eq!(first(&h, "Content-Type").unwrap(), "application/octet-stream");
}

#[test]
fn user_metadata_is_prefixed_unless_it_is_a_known_header() {
    let mut o = PutObjectOptions::default();
    for k in ["Color", "x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-server-side-encryption-aws-kms-key-id", "x-amz-storage-class", "X-Minio-Internal", "content-type", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "x-amz-object-lock-mode", "x-amz-object-lock-retain-until-date", "x-amz-website-redirect-location", "Content-Disposition", "content-language", "content-encoding"] {
        o.user_metadata.insert(k.to_string(), "v".to_string());
    }
    let h = o.header();
    assert_eq!(first(&h, "X-Amz-Meta-Color").unwrap(), "v");
    for plain in ["x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-storage-class", "X-Minio-Internal", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "Content-Disposition"] {
        assert!(h.contains_key(plain), "{plain} passes through unprefixed");
    }
    assert!(!h.contains_key("X-Amz-Meta-x-amz-meta-already"));
    // content-type from the metadata overrides nothing silently: the map holds both spellings
    assert!(h.contains_key("content-type"));
}

#[test]
fn url_helpers_handle_ports_and_ipv6() {
    let u = URL { scheme: "https".into(), host: "[::1]:9000".into(), path: "/p".into(), raw_query: "a=b".into() };
    assert_eq!((u.hostname().as_str(), u.port().as_str()), ("::1", "9000"));
    assert_eq!(u.string(), "https://[::1]:9000/p?a=b");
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
    let e = ErrorResponse { code: "C".into(), message: "m".into(), ..Default::default() };
    let boxed: Box<dyn std::error::Error> = Box::new(e.clone());
    assert_eq!(boxed.to_string(), "m");
    assert_eq!(e.error(), "m");
    let from_xml: ErrorResponse = quick_xml::de::from_str("<Error><Code>X</Code><Message>y</Message><RequestId>r</RequestId><HostId>h</HostId><Region>g</Region></Error>").unwrap();
    assert_eq!((from_xml.code.as_str(), from_xml.request_id.as_str(), from_xml.host_id.as_str(), from_xml.region.as_str()), ("X", "r", "h", "g"));
}

#[test]
fn xml_helpers_parse_escape_and_navigate() {
    let n = xml::parse(b"<?xml version=\"1.0\"?><Root xmlns=\"urn:x\"><A>1</A><B><C>c&amp;d</C><C><![CDATA[<raw>]]></C></B><Empty/><A>2</A></Root>").unwrap();
    assert_eq!(n.name, "Root");
    assert_eq!(n.text_of("A"), "1");
    assert_eq!(n.all("A").count(), 2);
    assert!(n.has("Empty") && !n.has("Nope"));
    assert_eq!(n.text_of("Nope"), "");
    let b = n.child("B").unwrap();
    assert_eq!(b.all("C").map(|c| c.text.clone()).collect::<Vec<_>>(), ["c&d", "<raw>"]);
    assert!(xml::parse(b"").is_err());
    assert!(xml::parse(b"<a><b></a>").unwrap_err().contains("XML syntax error"));
    assert!(xml::parse(b"<a>&bogus;</a>").unwrap_err().contains("XML text error"));
    assert_eq!(xml::escape("<a href=\"x\">'&'\t\n\r"), "&lt;a href=&#34;x&#34;&gt;&#39;&amp;&#39;&#x9;&#xA;&#xD;");
    assert_eq!(xml::escape("plain"), "plain");
    assert_eq!(xml::el("K", "a<b"), "<K>a&lt;b</K>");
    assert!(xml::XML_HEADER.starts_with("<?xml"));
    let _ = format!("{n:?}");
    assert!(xml::Node::default().children.is_empty());
}

#[test]
fn a_cleared_retention_mode_is_not_valid() {
    assert!(!RetentionMode::default().is_valid());
    assert!(!LegalHoldStatus::default().is_valid());
}
