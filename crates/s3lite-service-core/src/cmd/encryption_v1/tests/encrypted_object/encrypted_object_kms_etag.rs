use super::*;

#[tokio::test]
async fn the_etag_of_an_object_sealed_by_a_key_of_the_kms_or_read_with_a_copy_key_and_the_ranges_that_do_not_fit_the_object() {
    use crate::cmd::ObjectInfoEncRange;
    let config = config();
    // the ETag of an SSE-KMS object is the last 32 characters of the stored one, unless the object is the source of a copy
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3KMS, &mut metadata).await;
    let md5 = [0x11u8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: format!("{}{}", "ab".repeat(8), "cd".repeat(16)), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &no_headers(), &object, false).await, "cd".repeat(16));
    let copied = ObjectInfo { e_tag: sealed, ..object.clone() };
    assert_eq!(get_decrypted_e_tag(config, &no_headers(), &copied, true).await, hex::encode(md5), "the source of a copy of an SSE-KMS object");
    // the key of the copy source of an object that the client sealed
    let client_key = [6u8; 32];
    let (ssec_metadata, _) = stored(config, customer_headers(&client_key), b"x").await;
    let ssec = ObjectInfo { e_tag: "ab".repeat(32), user_defined: ssec_metadata, bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &copy_source_headers(&client_key), &ssec, true).await.len(), 64);

    // a range that starts behind the end of the object has no part to start in
    let mut metadata = HashMap::new();
    sealing_key(config, &crypto::S3, &mut metadata).await;
    let single = ObjectInfo { size: sio::encrypted_size(100).unwrap() as i64, user_defined: metadata, ..Default::default() };
    let (.., error) = single.get_decrypted_range(Some(&HTTPRangeSpec { is_suffix_length: false, start: 5000, end: 6000 }));
    assert!(error.is_some());

    assert_eq!(single.encrypted_size(), sio::encrypted_size(single.size as u64).unwrap() as i64);
}
