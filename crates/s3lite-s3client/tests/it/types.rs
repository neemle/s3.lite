//! Public data types: option headers, checksum types, URL helpers and the XML helpers.
use s3lite_gostd::domain::kernel::gotime;
use s3lite_s3client::xml;
use s3lite_s3client::*;

fn t(s: &str) -> gotime::Time {
    gotime::Time(chrono::DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&chrono::Utc))
}

fn first(h: &std::collections::HashMap<String, Vec<String>>, k: &str) -> Option<String> {
    h.get(k).and_then(|v| v.first()).cloned()
}

#[test]
fn put_options_header_maps_every_field() {
    let mut o = PutObjectOptions {
        ContentType: "text/plain".into(),
        ContentEncoding: "gzip".into(),
        ContentDisposition: "attachment".into(),
        ContentLanguage: "en".into(),
        CacheControl: "max-age=1".into(),
        Expires: t("2024-01-02T03:04:05Z"),
        Mode: "GOVERNANCE".into(),
        RetainUntilDate: t("2030-01-02T03:04:05Z"),
        LegalHold: "ON".into(),
        StorageClass: "STANDARD_IA".into(),
        WebsiteRedirectLocation: "/elsewhere".into(),
        ..Default::default()
    };
    o.UserTags.insert("b".into(), "2".into());
    o.UserTags.insert("a".into(), "1 1".into());
    o.CustomHeaders.insert("X-Custom".into(), vec!["1".into(), "2".into()]);
    o.ServerSideEncryption = Some(encrypt::NewSSE());
    o.Internal = AdvancedPutOptions {
        SourceVersionID: "sv".into(),
        SourceETag: "etag".into(),
        ReplicationStatus: ReplicationStatusFailed,
        SourceMTime: t("2024-01-02T03:04:05.5Z"),
        ReplicationRequest: true,
        RetentionTimestamp: t("2024-01-02T03:04:06Z"),
        TaggingTimestamp: t("2024-01-02T03:04:07Z"),
        LegalholdTimestamp: t("2024-01-02T03:04:08Z"),
        ReplicationValidityCheck: true,
    };
    let h = o.Header();
    assert_eq!(first(&h, "Content-Type").unwrap(), "text/plain");
    assert_eq!(first(&h, "Content-Encoding").unwrap(), "gzip");
    assert_eq!(first(&h, "Content-Disposition").unwrap(), "attachment");
    assert_eq!(first(&h, "Content-Language").unwrap(), "en");
    assert_eq!(first(&h, "Cache-Control").unwrap(), "max-age=1");
    assert_eq!(first(&h, "Expires").unwrap(), "Tue, 02 Jan 2024 03:04:05 GMT");
    assert_eq!(first(&h, "X-Amz-Object-Lock-Mode").unwrap(), "GOVERNANCE");
    assert_eq!(first(&h, "X-Amz-Object-Lock-Retain-Until-Date").unwrap(), "2030-01-02T03:04:05Z");
    assert_eq!(first(&h, "X-Amz-Object-Lock-Legal-Hold").unwrap(), "ON");
    assert_eq!(first(&h, "X-Amz-Storage-Class").unwrap(), "STANDARD_IA");
    assert_eq!(first(&h, "X-Amz-Website-Redirect-Location").unwrap(), "/elsewhere");
    assert_eq!(first(&h, "X-Amz-Tagging").unwrap(), "a=1+1&b=2");
    assert_eq!(h["X-Custom"], vec!["1".to_string(), "2".to_string()]);
    assert_eq!(first(&h, "X-Amz-Server-Side-Encryption").unwrap(), "AES256");
    assert_eq!(first(&h, "X-Amz-Replication-Status").unwrap(), "FAILED");
    assert_eq!(first(&h, "X-Minio-Source-Mtime").unwrap(), "2024-01-02T03:04:05.500Z");
    assert_eq!(first(&h, "X-Minio-Source-Etag").unwrap(), "etag");
    assert_eq!(first(&h, "X-Minio-Source-Replication-Request").unwrap(), "true");
    assert_eq!(first(&h, "X-Minio-Source-Replication-Check").unwrap(), "true");
    assert_eq!(first(&h, "X-Minio-Source-Replication-Retention-Timestamp").unwrap(), "2024-01-02T03:04:06Z");
    assert_eq!(first(&h, "X-Minio-Source-Replication-Tagging-Timestamp").unwrap(), "2024-01-02T03:04:07Z");
    assert_eq!(first(&h, "X-Minio-Source-Replication-LegalHold-Timestamp").unwrap(), "2024-01-02T03:04:08Z");
}

#[test]
fn put_options_default_header_is_just_the_content_type() {
    let h = PutObjectOptions::default().Header();
    assert_eq!(h.len(), 1);
    assert_eq!(first(&h, "Content-Type").unwrap(), "application/octet-stream");
}

#[test]
fn user_metadata_is_prefixed_unless_it_is_a_known_header() {
    let mut o = PutObjectOptions::default();
    for k in ["Color", "x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-server-side-encryption-aws-kms-key-id", "x-amz-storage-class", "X-Minio-Internal", "content-type", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "x-amz-object-lock-mode", "x-amz-object-lock-retain-until-date", "x-amz-website-redirect-location", "Content-Disposition", "content-language", "content-encoding"] {
        o.UserMetadata.insert(k.to_string(), "v".to_string());
    }
    let h = o.Header();
    assert_eq!(first(&h, "X-Amz-Meta-Color").unwrap(), "v");
    for plain in ["x-amz-meta-already", "X-Amz-Acl", "x-amz-grant-read", "X-Amz-Server-Side-Encryption", "x-amz-storage-class", "X-Minio-Internal", "Cache-Control", "expires", "x-amz-tagging", "x-amz-metadata-directive", "Content-Disposition"] {
        assert!(h.contains_key(plain), "{} passes through unprefixed", plain);
    }
    assert!(!h.contains_key("X-Amz-Meta-x-amz-meta-already"));
    // content-type from the metadata overrides nothing silently: the map holds both spellings
    assert!(h.contains_key("content-type"));
}

#[test]
fn checksum_types_encode_algorithm_and_flags() {
    assert!(!ChecksumNone.IsSet());
    assert!(ChecksumCRC32.IsSet());
    assert_eq!(ChecksumNone.Key(), "");
    assert_eq!(ChecksumNone.String(), "<invalid>");
    let table = [
        (ChecksumCRC32, "CRC32", "X-Amz-Checksum-Crc32"),
        (ChecksumCRC32C, "CRC32C", "X-Amz-Checksum-Crc32c"),
        (ChecksumSHA1, "SHA1", "X-Amz-Checksum-Sha1"),
        (ChecksumSHA256, "SHA256", "X-Amz-Checksum-Sha256"),
        (ChecksumCRC64NVME, "CRC64NVME", "X-Amz-Checksum-Crc64nvme"),
    ];
    for (c, name, key) in table {
        assert_eq!((c.String(), c.Key()), (name, key));
        assert!(!c.FullObjectRequested());
        assert!(c.Is(c) && c.Base() == c);
    }
    assert!(ChecksumFullObjectCRC32.FullObjectRequested());
    assert_eq!(ChecksumFullObjectCRC32.Base(), ChecksumCRC32);
    assert_eq!(ChecksumFullObjectCRC32C.String(), "CRC32C");
    assert!(ChecksumFullObjectCRC32.Is(ChecksumCRC32));
    assert!(!ChecksumCRC32.Is(ChecksumFullObjectCRC32));
}

#[test]
fn replication_status_and_enum_like_types() {
    assert_eq!(ReplicationStatusReplica.String(), "REPLICA");
    assert_eq!(ReplicationStatusPending.String(), "PENDING");
    assert_eq!(ReplicationStatusComplete.String(), "COMPLETE");
    assert_eq!(ReplicationStatus::default().String(), "");
    assert_eq!(serde_json::to_string(&ReplicationStatusFailed).unwrap(), "\"FAILED\"");
    assert_eq!(BucketLookupAuto, BucketLookupType::default());
    assert_ne!(BucketLookupDNS, BucketLookupPath);
    assert_eq!(StatObjectOptions::default().PartNumber, 0);
}

#[test]
fn url_helpers_handle_ports_and_ipv6() {
    let u = URL { Scheme: "https".into(), Host: "[::1]:9000".into(), Path: "/p".into(), RawQuery: "a=b".into() };
    assert_eq!((u.Hostname().as_str(), u.Port().as_str()), ("::1", "9000"));
    assert_eq!(u.String(), "https://[::1]:9000/p?a=b");
    let bare = URL { Host: "example.com".into(), ..Default::default() };
    assert_eq!((bare.Hostname().as_str(), bare.Port().as_str()), ("example.com", ""));
    assert_eq!(bare.String(), "example.com");
    let ipv6_no_port = URL { Host: "[::1]".into(), ..Default::default() };
    assert_eq!((ipv6_no_port.Hostname().as_str(), ipv6_no_port.Port().as_str()), ("::1", ""));
    let odd = URL { Host: "host:abc".into(), ..Default::default() };
    assert_eq!((odd.Hostname().as_str(), odd.Port().as_str()), ("host:abc", ""));
    // unparsable urls convert to a placeholder instead of panicking
    assert_eq!(URL { Host: "bad host".into(), Scheme: "http".into(), ..Default::default() }.to_std_url().host_str(), Some("invalid.invalid"));
}

#[test]
fn error_response_is_a_std_error() {
    let e = ErrorResponse { Code: "C".into(), Message: "m".into(), ..Default::default() };
    let boxed: Box<dyn std::error::Error> = Box::new(e.clone());
    assert_eq!(boxed.to_string(), "m");
    assert_eq!(e.Error(), "m");
    let from_xml: ErrorResponse = quick_xml::de::from_str("<Error><Code>X</Code><Message>y</Message><RequestId>r</RequestId><HostId>h</HostId><Region>g</Region></Error>").unwrap();
    assert_eq!((from_xml.Code.as_str(), from_xml.RequestID.as_str(), from_xml.HostID.as_str(), from_xml.Region.as_str()), ("X", "r", "h", "g"));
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
    let _ = format!("{:?}", n);
    assert!(xml::Node::default().children.is_empty());
}

#[test]
fn constants_keep_their_documented_values() {
    assert_eq!(signer::unsignedPayload, "UNSIGNED-PAYLOAD");
    assert_eq!(signer::signV4Algorithm, "AWS4-HMAC-SHA256");
    assert_eq!(signer::streamingEncoding, "aws-chunked");
}

#[test]
fn a_cleared_retention_mode_is_not_valid() {
    assert!(!RetentionMode::default().IsValid());
    assert!(!LegalHoldStatus::default().IsValid());
}
