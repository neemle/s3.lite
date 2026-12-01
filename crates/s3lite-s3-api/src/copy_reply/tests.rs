use super::*;
use http::HeaderValue;
use s3lite_time::Timestamp;
use s3s::dto::ETag;
use std::time::{Duration, SystemTime};

#[test]
fn a_finished_copy_answers_the_result_document_of_the_object_it_wrote() {
    let written = ObjectInfo {
        e_tag: "5b3c2a8-3".to_string(),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    };
    let out = output(&written, &HashMap::new(), "v1");
    let result = out.copy_object_result.expect("a copy always answers a result document");
    assert_eq!(result.e_tag, Some(ETag::Strong("5b3c2a8-3".to_string())), "the multipart suffix of the copied ETag survives");
    assert_eq!(result.last_modified, Some(s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))));
    assert_eq!(out.copy_source_version_id.as_deref(), Some("v1"), "the version of the source that was read is named");
    assert_eq!(result.checksum_crc32, None, "an object with no stored checksum answers none");
    let unversioned = output(&written, &HashMap::new(), "");
    assert_eq!(unversioned.copy_source_version_id, None, "a source with no version id names nothing");
}

#[test]
fn the_customer_key_of_the_copy_source_never_travels_as_a_header_of_the_destination() {
    let mut asked = HeaderMap::new();
    asked.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, HeaderValue::from_static("AES256"));
    asked.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, HeaderValue::from_static("AES256"));
    asked.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, HeaderValue::from_static("c2VjcmV0"));
    asked.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, HeaderValue::from_static("bm9wZQ=="));
    let destination = destination_headers(&asked);
    assert!(destination.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION), "the encryption of the destination is kept");
    assert!(!destination.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM));
    assert!(!destination.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY), "the key of the source must not decrypt the destination");
    assert!(!destination.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5));
    assert_eq!(asked.len(), 4, "the headers of the request are copied, not moved");
}