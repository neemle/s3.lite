use super::*;

#[test]
fn bucket_encryption_validation_maps_an_unusable_kms_id_to_malformed_xml() {
    let config = |id: &str| {
        let xml = format!("<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{id}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>");
        from_stored_xml::<ServerSideEncryptionConfiguration>(xml.as_bytes(), &[]).unwrap()
    };
    let error = parsed(&config("arn:aws:kms:")).unwrap_err();
    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(error.message().is_some_and(|message| message.contains("MasterKeyID contains unsupported characters")));
    assert_eq!(parsed(&config("arn:aws:kms:archive-key")).unwrap().key_id(), "archive-key");
}
