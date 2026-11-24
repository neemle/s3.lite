//! What the encryption code answers to requests and objects that are made wrong: keys the client sends without their parts, a KMS
//! header that names no context, sealed metadata of nothing, and the objects of the KMS that cannot be told by their sizes.
use crate::cmd::*;
use crate::cmd::{decrypt_e_tag, decrypt_e_tags};
use crate::internal::http as xhttp;
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::ObjectInfo;
use std::collections::HashMap;
use std::io::Cursor;
use crate::cmd::encryption_v1::decrypt_meta::decrypt_meta;
use crate::cmd::encryption_v1::tests::constants::{BUCKET, OBJECT};
use crate::cmd::encryption_v1::tests::headers_key::{config, copy_source_headers, customer_headers, headers_of, info_of, no_headers, read_all, request, sealing_key, stored};
use tokio_util::sync::CancellationToken;

fn kms_headers_with_a_context_that_is_no_context() -> ::http::HeaderMap {
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "test-key"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, "!!! not base64")])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sealed_metadata_of_nothing_stays_nothing_and_a_client_key_that_cannot_be_read_fails_it() {
    let config = config();
    let info = ObjectInfo::default();

    let empty = decrypt_meta(config, &info, &no_headers(), ("key", Vec::new())).await.expect("nothing to open");
    assert!(empty.is_empty());

    let half_a_key = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256")]);
    assert!(decrypt_meta(config, &info, &half_a_key, ("key", vec![1, 2, 3])).await.is_err(), "a copy source key without its key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_with_a_server_side_encryption_header_of_any_kind_is_refused_and_so_is_a_head() {
    let (config, key) = (config(), [3u8; 32]);
    let ctx = s3lite_ctx::Ctx::background();
    let (metadata, data) = stored(config, customer_headers(&key), &[5u8; 100]).await;
    let kms_headers = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms")]);

    for (method, headers) in [(::http::Method::HEAD, headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])), (::http::Method::GET, kms_headers)] {
        let mut info = info_of(metadata.clone(), &data);
        let (_, error) = decrypt_object_info((config, &ctx), &mut info, Some(&request(method.clone(), headers, 0))).await;
        assert!(s3lite_errkit::has(&error.expect("refused"), &EncryptionError::InvalidEncryptionParameters), "{method}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_of_several_parts_is_described_by_its_parts_and_keeps_its_etag() {
    let (config, key) = (config(), [3u8; 32]);
    let ctx = s3lite_ctx::Ctx::background();
    let (mut metadata, data) = stored(config, customer_headers(&key), &[5u8; 100]).await;
    metadata.insert(crypto::META_MULTIPART.to_string(), String::new());
    let mut info = info_of(metadata, &data);
    info.e_tag = "0123456789abcdef0123456789abcdef-2".to_string();
    info.size = 100;

    let head = request(::http::Method::GET, customer_headers(&key), 0);
    let (encrypted, error) = decrypt_object_info((config, &ctx), &mut info, Some(&head)).await;

    assert!(encrypted, "{error:?}");
    assert_eq!(info.e_tag, "0123456789abcdef0123456789abcdef-2", "the ETag of the parts is no sealed ETag");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kms_header_that_names_no_context_cannot_seal_a_new_object() {
    let config = config();
    let head = request(::http::Method::PUT, kms_headers_with_a_context_that_is_no_context(), 10);
    assert!(set_encryption_metadata(config, &head, BUCKET, OBJECT, &mut HashMap::new()).await.is_err());
    let target = ObjRef { bucket: BUCKET, object: OBJECT };
    let sealed = encrypt_request((config, &s3lite_ctx::Ctx::background()), Box::new(Cursor::new(vec![1u8; 10])), &head, target, &mut HashMap::new()).await;
    assert!(sealed.is_err());

    let no_key = request(::http::Method::PUT, headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256")]), 10);
    let sealed = encrypt_request((config, &s3lite_ctx::Ctx::background()), Box::new(Cursor::new(vec![1u8; 10])), &no_key, ObjRef { bucket: BUCKET, object: OBJECT }, &mut HashMap::new()).await;
    assert!(sealed.is_err(), "a client key without its key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etags_of_objects_that_cannot_be_opened_fail_the_batch() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let not_sealed = ObjectInfo { e_tag: "ab".repeat(40), user_defined: metadata.clone(), ..Default::default() };
    assert!(decrypt_e_tag(&key, &not_sealed).is_err(), "a hex string that is no sealed ETag");

    let ctx = CancellationToken::new();
    // an object of the client key and one of the KMS that is marked as parts are no single-part objects of the KMS
    let mut multipart = ObjectInfo { e_tag: "0123456789abcdef0123456789abcdef-2".to_string(), user_defined: metadata, actual_size: Some(10), size: 10, ..Default::default() };
    multipart.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    let mut objects = vec![multipart.clone()];
    decrypt_e_tags(&ctx, None, &mut objects).await.expect("an object of parts is adjusted and not opened");
    assert_eq!(objects[0].e_tag, multipart.e_tag);

    // the size of an encrypted object that is no encrypted size is an error of the batch
    let mut broken = multipart.clone();
    broken.actual_size = None;
    broken.size = 1;
    assert!(decrypt_e_tags(&ctx, None, &mut [broken]).await.is_err());
    // an ETag that is not an ETag too
    let mut garbled = multipart.clone();
    garbled.e_tag = "%%%".to_string();
    assert!(decrypt_e_tags(&ctx, None, &mut [garbled]).await.is_err());
}

fn customer_object() -> impl std::future::Future<Output = ObjectInfo> {
    async {
        let (metadata, data) = stored(config(), customer_headers(&[3u8; 32]), &[5u8; 100]).await;
        info_of(metadata, &data)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_source_key_that_is_no_key_and_a_read_without_the_key_of_the_client_fail() {
    let (config, ctx) = (config(), s3lite_ctx::Ctx::background());
    let info = customer_object().await;
    let source = DecryptSource { object: s3lite_ports::cmd::ObjectRef::new(BUCKET, OBJECT), seq_number: 0, metadata: &info.user_defined };
    let half_a_key = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256")]);
    assert!(decrypt_copy_request_r(config, Box::new(Cursor::new(Vec::new())), &half_a_key, &source).await.is_err());

    assert!(source_client_key(&no_headers(), &info, true).is_err(), "an object of the client key is read with the key");
    assert!(source_client_key(&no_headers(), &info, false).is_err());
    let mut parts = info.clone();
    parts.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    parts.e_tag = "0123456789abcdef0123456789abcdef-2".to_string();
    let request = BlocksRequest { seq_number: 0, part_start: 0, object_info: &parts, copy_source: false };
    assert!(decrypt_blocks_request_r(config, Box::new(Cursor::new(Vec::new())), &no_headers(), request).await.is_err(), "the parts of the client key are opened with the key");
    let _ = ctx;

    // a copy source that names half a key, and a read of a copy that names none
    assert!(source_client_key(&half_a_key, &info, true).is_err());
    let plain_source = DecryptSource { object: s3lite_ports::cmd::ObjectRef::new(BUCKET, OBJECT), seq_number: 0, metadata: &info.user_defined };
    let _ = decrypt_copy_request_r(config, Box::new(Cursor::new(Vec::new())), &no_headers(), &plain_source).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_reads_the_object_as_it_is_stored_whatever_key_the_request_brings() {
    let info = customer_object().await;
    let options = s3lite_ports::cmd::ObjectOptions { transition: s3lite_ports::cmd::TransitionOptions { restore_request: Some(Default::default()), ..Default::default() }, ..Default::default() };
    check_ssec_read_key(&no_headers(), &info, &options).expect("no key is asked for");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_parts_of_an_encrypted_object_that_are_no_encrypted_sizes_cannot_be_ranged_or_read() {
    let mut info = customer_object().await;
    info.size = 10;
    info.parts = vec![s3lite_types::cmd::ObjectPartInfo { number: 1, size: 3, actual_size: 3, ..Default::default() }];
    assert!(s3lite_errkit::has(&part_number_to_range_spec(&info, 1).unwrap_err(), &TamperError::ObjectTampered));

    let options = s3lite_ports::cmd::ObjectOptions { part_number: 1, ..Default::default() };
    assert!(new_get_object_reader(config(), None, info, &options, &no_headers()).await.is_err(), "the range of the part cannot be told");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_with_an_unknown_compression_or_a_size_that_is_no_size_cannot_be_read() {
    let compressed = |scheme: &str, actual_size: Option<&str>| {
        let mut info = ObjectInfo { size: 10, ..Default::default() };
        info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), scheme.to_string());
        if let Some(actual_size) = actual_size {
            info.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), actual_size.to_string());
        }
        info
    };
    let options = s3lite_ports::cmd::ObjectOptions::default();
    assert!(new_get_object_reader(config(), None, compressed("bogus", None), &options, &no_headers()).await.is_err());
    assert!(new_get_object_reader(config(), None, compressed(COMPRESSION_ALGORITHM_V2, Some("not a size")), &options, &no_headers()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_of_one_part_is_opened_with_the_key_of_the_request_or_with_the_key_of_the_copy_source() {
    let (config, key) = (config(), [3u8; 32]);
    let (metadata, data) = stored(config, customer_headers(&key), &[5u8; 100]).await;
    let info = info_of(metadata, &data);

    let own = BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source: false };
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(data.clone())), &customer_headers(&key), own).await.expect("opened by the key of the request");
    assert_eq!(read_all(reader).unwrap(), vec![5u8; 100]);

    let copied = BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source: true };
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(data)), &copy_source_headers(&key), copied).await.expect("opened by the key of the copy source");
    assert_eq!(read_all(reader).unwrap(), vec![5u8; 100]);
}
