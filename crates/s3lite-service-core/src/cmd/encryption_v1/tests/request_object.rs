use crate::cmd::*;
use crate::cmd::{EncryptionError, decrypt_object_info, decrypt_object_meta_no_header, new_decrypt_reader_with_object_key, parse_sse_copy_customer_request, parse_sse_customer_header, parse_sse_customer_request};
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use std::collections::HashMap;
use s3lite_types::domain::types::RequestError;
use s3lite_crypto::internal::crypto;
use s3lite_ctx::Ctx;
use std::io::Cursor;
use crate::cmd::encryption_v1::tests::headers_key::{config, copy_source_headers, customer_headers, info_of, no_headers, request, s3_headers, stored};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_for_an_encrypted_object_needs_the_keys_the_object_was_sealed_with() {
    let (config, key) = (config(), [3u8; 32]);
    let ctx = Ctx::background();
    let env = (config, &ctx);
    let (ssec_metadata, ssec_data) = stored(config, customer_headers(&key), &[5u8; 1000]).await;
    let mut ssec = info_of(ssec_metadata, &ssec_data);
    ssec.e_tag = "0123456789abcdef0123456789abcdef-99".to_string();
    let get = |headers: ::http::HeaderMap| request(::http::Method::GET, headers, 0);

    let mut directory = ObjectInfo { is_dir: true, ..Default::default() };
    assert!(!decrypt_object_info(env, &mut directory, Some(&get(no_headers()))).await.0);
    let (encrypted, error) = decrypt_object_info(env, &mut ssec.clone(), None).await;
    assert!(!encrypted && s3lite_errkit::has(&error.unwrap(), &RequestError::InvalidArgument));

    let (encrypted, error) = decrypt_object_info(env, &mut ssec.clone(), Some(&get(s3_headers()))).await;
    assert!(!encrypted && s3lite_errkit::has(&error.unwrap(), &EncryptionError::InvalidEncryptionParameters), "the server-side encryption header does not belong in a read");
    let mut plain = info_of(HashMap::new(), b"plain");
    let (encrypted, error) = decrypt_object_info(env, &mut plain, Some(&get(customer_headers(&key)))).await;
    assert!(!encrypted && s3lite_errkit::has(&error.unwrap(), &EncryptionError::InvalidEncryptionParameters), "a key for an object that is not encrypted");
    let mut copied = info_of(HashMap::new(), b"plain");
    let mut copy_headers = customer_headers(&key);
    copy_headers.insert(::http::HeaderName::from_static("x-amz-copy-source"), "/bkt/obj".parse().unwrap());
    assert!(decrypt_object_info(env, &mut copied, Some(&request(::http::Method::PUT, copy_headers, 0))).await.1.is_none(), "a copy may carry keys for the destination");
    assert!(!decrypt_object_info(env, &mut plain, Some(&get(no_headers()))).await.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_sealed_with_a_key_is_opened_only_by_the_request_that_brings_the_key() {
    let (config, key) = (config(), [3u8; 32]);
    let ctx = Ctx::background();
    let env = (config, &ctx);
    let (ssec_metadata, ssec_data) = stored(config, customer_headers(&key), &[5u8; 1000]).await;
    let mut ssec = info_of(ssec_metadata, &ssec_data);
    ssec.e_tag = "0123456789abcdef0123456789abcdef-99".to_string();
    let get = |headers: ::http::HeaderMap| request(::http::Method::GET, headers, 0);

    let (encrypted, error) = decrypt_object_info(env, &mut ssec.clone(), Some(&get(no_headers()))).await;
    assert!(encrypted && s3lite_errkit::has(&error.unwrap(), &EncryptionError::EncryptedObject), "an SSE-C object without a key");

    let replica = with_replication_trust(&ctx, true, true);
    let (encrypted, error) = decrypt_object_info((config, &replica), &mut ssec.clone(), Some(&get(no_headers()))).await;
    assert!(encrypted && error.is_none(), "an authenticated replication request reads ciphertext");
    let unauthenticated = with_replication_trust(&ctx, false, true);
    let (encrypted, error) = decrypt_object_info((config, &unauthenticated), &mut ssec.clone(), Some(&get(no_headers()))).await;
    assert!(encrypted && s3lite_errkit::has(&error.unwrap(), &EncryptionError::EncryptedObject));
    let (server_metadata, server_data) = stored(config, s3_headers(), b"server sealed").await;
    let mut server = info_of(server_metadata, &server_data);
    server.e_tag = "0123456789abcdef0123456789abcdef-5".to_string();
    let (_, error) = decrypt_object_info(env, &mut server.clone(), Some(&get(customer_headers(&key)))).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &EncryptionError::EncryptedObject), "a key of the client for an object the server sealed");

    let mut copy = customer_headers(&key);
    copy.insert(::http::HeaderName::from_static("x-amz-copy-source"), "/bkt/server-sealed".parse().unwrap());
    let (encrypted, error) = decrypt_object_info(env, &mut server.clone(), Some(&request(::http::Method::PUT, copy, 0))).await;
    assert!(encrypted && error.is_none(), "the copy's destination key does not try to open the server-sealed source");

    let (encrypted, error) = decrypt_object_info(env, &mut ssec.clone(), Some(&get(customer_headers(&key)))).await;
    assert!(encrypted && error.is_none());
    let (encrypted, error) = decrypt_object_info(env, &mut server.clone(), Some(&get(no_headers()))).await;
    assert!(encrypted && error.is_none());
    let mut broken = ssec.clone();
    broken.size = 3;
    let (encrypted, error) = decrypt_object_info(env, &mut broken, Some(&get(customer_headers(&key)))).await;
    assert!(encrypted && error.is_some(), "a size that is no encrypted size");
    let mut single = ssec.clone();
    single.e_tag = "0123456789abcdef0123456789abcdef".to_string();
    assert!(decrypt_object_info(env, &mut single, Some(&get(customer_headers(&key)))).await.1.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_checksums_of_an_encrypted_object_are_sealed_with_its_key_and_opened_with_the_headers_of_the_request() {
    let config = config();
    let (metadata, data) = stored(config, s3_headers(), b"checksummed").await;
    let object = info_of(metadata, &data);
    let headers = no_headers();
    let encrypt = object.metadata_encrypt_fn(config, &headers).await.unwrap().expect("a server sealed object has a key for its metadata");
    let sealed = encrypt("object-checksum", b"checksum bytes");
    assert_ne!(sealed, b"checksum bytes");
    assert!(encrypt("object-checksum", b"").is_empty(), "nothing to seal");
    let with_checksum = ObjectInfo { checksum: sealed, ..object.clone() };
    assert_eq!(with_checksum.decrypt_checksum(config, &headers).await.unwrap(), b"checksum bytes");
    assert_eq!(object.decrypt_checksum(config, &headers).await.unwrap(), Vec::<u8>::new(), "no checksum, nothing to open");
    let broken = ObjectInfo { checksum: vec![1, 2, 3], ..object.clone() };
    assert!(broken.decrypt_checksum(config, &headers).await.is_err());
    let plain = ObjectInfo { checksum: b"plain".to_vec(), ..ObjectInfo::default() };
    assert_eq!(plain.decrypt_checksum(config, &headers).await.unwrap(), b"plain");
    assert!(plain.metadata_encrypt_fn(config, &headers).await.unwrap().is_none(), "an object that is not encrypted has no metadata key");
}

/// An object sealed by the server (SSE-S3) with a short payload.
async fn checksummed_object() -> ObjectInfo {
    let (metadata, data) = stored(config(), s3_headers(), b"checksummed").await;
    info_of(metadata, &data)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_opened_checksums_are_read_from_the_bytes_or_not_at_all_when_they_cannot_be_opened() {
    let config = config();
    let object = checksummed_object().await;
    let headers = no_headers();
    let encrypt = object.metadata_encrypt_fn(config, &headers).await.unwrap().expect("a server sealed object has a key for its metadata");
    let with_checksum = ObjectInfo { checksum: encrypt("object-checksum", b"checksum bytes"), ..object.clone() };
    let broken = ObjectInfo { checksum: vec![1, 2, 3], ..object.clone() };

    // the opened checksums are read from the bytes, or not at all when they cannot be opened
    assert_eq!(object.decrypt_checksums(config, 0, &headers).await, (None, false), "no checksum");
    let (checksums, multipart) = broken.decrypt_checksums(config, 0, &headers).await;
    assert!(checksums.is_none() && !multipart);
    assert_eq!(broken.decrypt_checksums(config, 2, &headers).await, (None, true), "a part checksum that cannot be opened");
    let with_parts = ObjectInfo { checksum: b"x".to_vec(), parts: vec![ObjectPartInfo { number: 2, checksums: Some(HashMap::from([("CRC32".to_string(), "abc".to_string())])), ..Default::default() }], ..ObjectInfo::default() };
    let (found, multipart) = with_parts.decrypt_checksums(config, 2, &headers).await;
    assert!(multipart && found.unwrap().contains_key("CRC32"), "the checksum of a part of an object that is not sealed by the client");
    let _ = with_checksum.decrypt_checksums(config, 0, &headers).await;
    let mut parts_object = with_checksum.clone();
    parts_object.decrypt_parts_checksums(config, &headers).await;
    ObjectInfo::default().decrypt_parts_checksums(config, &headers).await;
    broken.clone().decrypt_parts_checksums(config, &headers).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_of_a_client_sealed_object_comes_from_the_headers_of_the_request() {
    let config = config();

    // the key of a client sealed object comes from the headers of the request
    let key = [8u8; 32];
    let (customer_metadata, customer_data) = stored(config, customer_headers(&key), b"by the client").await;
    let by_client = info_of(customer_metadata, &customer_data);
    assert!(by_client.metadata_encrypt_fn(config, &customer_headers(&key)).await.unwrap().is_none(), "without a copy source key there is none to seal with");
    let encrypt = by_client.metadata_encrypt_fn(config, &copy_source_headers(&key)).await.unwrap().expect("the copy source key opens the object key");
    let copied = ObjectInfo { checksum: encrypt("object-checksum", b"for a copy"), ..by_client.clone() };
    assert_eq!(copied.decrypt_checksum(config, &copy_source_headers(&key)).await.unwrap(), b"for a copy");
    assert_eq!(copied.decrypt_checksum(config, &customer_headers(&key)).await.unwrap(), b"for a copy", "the customer key of the request opens it too");
    assert!(copied.decrypt_checksum(config, &copy_source_headers(&[1u8; 32])).await.is_err());
    assert!(by_client.metadata_encrypt_fn(config, &copy_source_headers(&[1u8; 32])).await.is_err());
    // the checksums of an object are opened for the conversion to an object info, without a request
    assert_eq!(decrypt_object_meta_no_header(config, &copied, &key, "object-checksum", copied.checksum.clone()).unwrap(), b"for a copy");
    assert!(decrypt_object_meta_no_header(config, &copied, &key, "object-checksum", Vec::new()).unwrap().is_empty());
}

#[test]
fn the_sse_c_headers_of_a_request_and_of_a_copy_source_are_parsed_and_must_not_mix_with_server_encryption() {
    let key = [3u8; 32];
    assert_eq!(parse_sse_customer_header(&customer_headers(&key)).unwrap(), key);
    assert_eq!(parse_sse_customer_request(&request(::http::Method::PUT, customer_headers(&key), 0)).unwrap(), key);
    let mut mixed = customer_headers(&key);
    mixed.extend(s3_headers());
    assert!(s3lite_errkit::has(&parse_sse_customer_header(&mixed).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));

    assert_eq!(parse_sse_copy_customer_request(&copy_source_headers(&key), &HashMap::new()).unwrap(), key);
    let sealed_by_server = HashMap::from([(crypto::META_SEALED_KEY_S3.to_string(), "x".to_string())]);
    assert!(s3lite_errkit::has(&parse_sse_copy_customer_request(&copy_source_headers(&key), &sealed_by_server).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));
    assert!(parse_sse_copy_customer_request(&no_headers(), &HashMap::new()).is_err());
}

#[test]
fn a_reader_cannot_be_made_from_a_key_that_is_not_32_bytes() {
    assert!(new_decrypt_reader_with_object_key(Box::new(Cursor::new(Vec::new())), &[1u8; 5], 0).is_err());
    assert!(ObjectInfo::default().get_decrypted_range(None).5.is_some());
}
