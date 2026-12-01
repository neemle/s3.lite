use super::*;

#[test]
fn the_tag_of_an_encrypted_multipart_upload_keeps_its_part_count() {
    let etag = "d41d8cd98f00b204e9800998ecf8427e-2";

    assert_eq!(plain_etag(etag), etag);
}

#[test]
fn the_response_for_kms_without_context_emits_the_algorithm_and_key_only() {
    let object = ObjectInfo {
        user_defined: HashMap::from([(crypto::META_KEY_ID.into(), "archive".into())]),
        ..Default::default()
    };
    let mut headers = HeaderMap::new();

    kms_headers(&object, &mut headers);

    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "aws:kms");
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID], "arn:aws:kms:archive");
    assert!(!headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT));
}
