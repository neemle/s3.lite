//! Server-side encryption of objects: the keys of the three kinds (SSE-C of the client, SSE-S3 and SSE-KMS of the KMS) sealed
//! into the metadata, the streams encrypted and decrypted again, the ETags and ranges of encrypted objects, and the rotation of
//! the keys.
use std::sync::Arc;
use s3lite_service_core::cmd::BlocksRequest;
use s3lite_service_core::cmd::DecryptSource;
use crate::ENCRYPT_BUFFER_THRESHOLD;
use s3lite_service_core::cmd::EncryptionError;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::HTTPRangeSpec;
use std::collections::HashMap;
use s3lite_service_core::cmd::KeyRotation;
use s3lite_service_core::cmd::ObjRef;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectPartInfo;
use s3lite_service_core::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use crate::RotateKeyRequest;
use s3lite_service_core::cmd::SealRequest;
use s3lite_types::reloc::api_errors::TamperError;
use crate::check_ssec_read_key;
use s3lite_service_core::cmd::decrypt_blocks_request_r;
use s3lite_service_core::cmd::decrypt_copy_request_r;
use crate::decrypt_e_tag;
use crate::decrypt_e_tags;
use crate::decrypt_object_info;
use crate::decrypt_object_meta_no_header;
use s3lite_service_core::cmd::decrypt_object_meta_with;
use s3lite_service_core::cmd::decrypt_request_with_sequence_number_r;
use s3lite_service_core::cmd::encrypt;
use crate::encrypt_request;
use s3lite_service_core::cmd::get_decrypted_e_tag;
use s3lite_service_core::cmd::hmac_sha256;
use s3lite_service_core::cmd::new_decrypt_reader_with_object_key;
use s3lite_service_core::cmd::new_encrypt_metadata_with;
use s3lite_service_core::cmd::parse_sse_copy_customer_request;
use s3lite_service_core::cmd::parse_sse_customer_header;
use crate::parse_sse_customer_request;
use crate::rotate_key;
use s3lite_service_core::cmd::rotate_key_with_target_with;
use crate::set_encryption_metadata;
use s3lite_service_core::cmd::try_decrypt_e_tag;
use s3lite_service_core::cmd::AppState;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_crypto::internal::kms;
use s3lite_sio;
use md5::{Digest as _, Md5};
use s3lite_ctx::Ctx;
use std::io::{Cursor, Read};

const BUCKET: &str = "bkt";
const OBJECT: &str = "dir/obj";
const KEY_ID: &str = "test-key";

fn config() -> &'static ConfigState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cfg.kms.write() = Some(Arc::from(kms::new_builtin(KEY_ID, &[7u8; 32]).expect("a builtin key")));
    &app.cfg
}

fn config_without_kms() -> &'static ConfigState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    &app.cfg
}

fn headers_of(pairs: &[(&str, &str)]) -> ::http::HeaderMap {
    let mut headers = ::http::HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(::http::HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).unwrap(), value.parse().unwrap());
    }
    headers
}

fn encoded(key: &[u8; 32]) -> (String, String) {
    (base64::engine::general_purpose::STANDARD.encode(key), base64::engine::general_purpose::STANDARD.encode(Md5::digest(key)))
}

fn customer_headers(key: &[u8; 32]) -> ::http::HeaderMap {
    let (key, digest) = encoded(key);
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &key), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &digest)])
}

fn copy_source_headers(key: &[u8; 32]) -> ::http::HeaderMap {
    let (key, digest) = encoded(key);
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY, &key), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_KEY_MD5, &digest)])
}

fn kms_headers(key_id: &str, context: Option<&str>) -> ::http::HeaderMap {
    let context = context.map(|json| base64::engine::general_purpose::STANDARD.encode(json));
    let mut pairs = vec![(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, key_id)];
    if let Some(context) = context.as_deref() {
        pairs.push((xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, context));
    }
    headers_of(&pairs)
}

fn s3_headers() -> ::http::HeaderMap {
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])
}

fn request(method: ::http::Method, headers: ::http::HeaderMap, content_length: i64) -> ReqHead {
    let mut head = ReqHead::new(&method, &"/bkt/dir/obj".parse().unwrap(), &headers, "127.0.0.1:1", false);
    head.content_length = content_length;
    head
}

fn read_all(mut reader: Box<dyn Read + Send>) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    Ok(data)
}

/// The object a PUT with these headers stores: its metadata and the encrypted bytes.
async fn stored(config: &'static ConfigState, headers: ::http::HeaderMap, plain: &[u8]) -> (HashMap<String, String>, Vec<u8>) {
    let mut metadata = HashMap::new();
    let head = request(::http::Method::PUT, headers, plain.len() as i64);
    let (reader, _) = encrypt_request((config, &Ctx::background()), Box::new(Cursor::new(plain.to_vec())), &head, ObjRef { bucket: BUCKET, object: OBJECT }, &mut metadata).await.expect("encrypt");
    (metadata, read_all(reader).unwrap())
}

async fn stored_error(config: &'static ConfigState, headers: ::http::HeaderMap) -> Error {
    let mut metadata = HashMap::new();
    let head = request(::http::Method::PUT, headers, 10);
    encrypt_request((config, &Ctx::background()), Box::new(Cursor::new(vec![1u8; 10])), &head, ObjRef { bucket: BUCKET, object: OBJECT }, &mut metadata).await.err().expect("the object cannot be sealed")
}

fn info_of(metadata: HashMap<String, String>, encrypted: &[u8]) -> ObjectInfo {
    ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: encrypted.len() as i64, user_defined: metadata, e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..Default::default() }
}

fn source(metadata: &HashMap<String, String>) -> DecryptSource<'_> {
    DecryptSource { object: ObjectRef::new(BUCKET, OBJECT), seq_number: 0, metadata }
}

fn no_headers() -> ::http::HeaderMap {
    ::http::HeaderMap::new()
}

async fn sealing_key(config: &'static ConfigState, kind: &'static dyn crypto::Type, metadata: &mut HashMap<String, String>) -> crypto::ObjectKey {
    new_encrypt_metadata_with(config, SealRequest { kind: Some(kind), key_id: "", key: &[4u8; 32], bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::default() }, metadata).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_sealed_with_the_key_of_the_client_is_read_back_only_with_that_key() {
    let (config, key) = (config(), [3u8; 32]);
    let plain: Vec<u8> = (0..300_000u32).map(|index| index as u8).collect();
    let (metadata, encrypted) = stored(config, customer_headers(&key), &plain).await;
    assert!(crypto::SSEC.is_encrypted(&metadata));
    assert_eq!(encrypted.len() as u64, sio::encrypted_size(plain.len() as u64).unwrap());

    let decrypted = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted.clone())), &customer_headers(&key), &source(&metadata)).await.expect("decrypt");
    assert_eq!(read_all(decrypted).unwrap(), plain);
    assert!(decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted.clone())), &customer_headers(&[4u8; 32]), &source(&metadata)).await.is_err(), "another key");
    assert!(decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted.clone())), &no_headers(), &source(&metadata)).await.is_err(), "no key");

    // a copy reads the source with the keys of the copy-source headers
    let copied = decrypt_copy_request_r(config, Box::new(Cursor::new(encrypted.clone())), &copy_source_headers(&key), &source(&metadata)).await.expect("decrypt the source of a copy");
    assert_eq!(read_all(copied).unwrap(), plain);
    assert!(decrypt_copy_request_r(config, Box::new(Cursor::new(encrypted)), &copy_source_headers(&[9u8; 32]), &source(&metadata)).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_sealed_by_the_kms_is_read_back_without_a_key_of_the_client() {
    let config = config();
    let plain = vec![42u8; 5000];
    let (metadata, encrypted) = stored(config, s3_headers(), &plain).await;
    assert!(crypto::S3.is_encrypted(&metadata));
    let decrypted = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted)), &no_headers(), &source(&metadata)).await.unwrap();
    assert_eq!(read_all(decrypted).unwrap(), plain);
    assert_eq!(decrypt_object_meta_with(config, &[], BUCKET, OBJECT, &metadata).await.unwrap().len(), 32);
    assert!(s3lite_errkit::has(&decrypt_object_meta_with(config_without_kms(), &[], BUCKET, OBJECT, &metadata).await.unwrap_err(), &EncryptionError::KMSNotConfigured));
    assert!(s3lite_errkit::has(&stored_error(config_without_kms(), s3_headers()).await, &EncryptionError::KMSNotConfigured));

    // with a key named by the client and a context
    let (metadata, encrypted) = stored(config, kms_headers(KEY_ID, Some(r#"{"project":"alpha"}"#)), &plain).await;
    assert!(crypto::S3KMS.is_encrypted(&metadata));
    let decrypted = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted)), &no_headers(), &source(&metadata)).await.unwrap();
    assert_eq!(read_all(decrypted).unwrap(), plain);
    assert!(s3lite_errkit::has(&decrypt_object_meta_with(config_without_kms(), &[], BUCKET, OBJECT, &metadata).await.unwrap_err(), &EncryptionError::KMSNotConfigured));
    assert!(s3lite_errkit::has(&stored_error(config, kms_headers("no-such-key", None)).await, &EncryptionError::KMSKeyNotFound));
    assert!(s3lite_errkit::has(&stored_error(config_without_kms(), kms_headers(KEY_ID, None)).await, &EncryptionError::KMSNotConfigured));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_metadata_of_a_new_object_follows_the_headers_and_a_big_body_is_buffered() {
    let (config, key) = (config(), [5u8; 32]);
    let sealed = |headers: ::http::HeaderMap| async move {
        let mut metadata = HashMap::new();
        set_encryption_metadata(config, &request(::http::Method::PUT, headers, 10), BUCKET, OBJECT, &mut metadata).await.map(|()| metadata)
    };
    assert!(crypto::SSEC.is_encrypted(&sealed(customer_headers(&key)).await.unwrap()));
    assert!(crypto::S3KMS.is_encrypted(&sealed(kms_headers(KEY_ID, Some(r#"{"a":"b"}"#))).await.unwrap()));
    assert!(crypto::S3.is_encrypted(&sealed(s3_headers()).await.unwrap()));
    assert!(sealed(headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES128")])).await.is_err(), "an unknown algorithm");
    assert!(sealed(no_headers()).await.is_err(), "no encryption requested: nothing to seal");

    let big = request(::http::Method::PUT, s3_headers(), ENCRYPT_BUFFER_THRESHOLD + 1);
    let mut metadata = HashMap::new();
    encrypt_request((config, &Ctx::background()), Box::new(Cursor::new(vec![1u8; 100])), &big, ObjRef { bucket: BUCKET, object: OBJECT }, &mut metadata).await.expect("a body above the threshold");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_sealed_key_of_an_unsupported_kind_is_refused() {
    let config = config();
    let mut metadata = HashMap::new();
    let request = SealRequest { kind: None, key_id: "", key: &[], bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::default() };
    let error = new_encrypt_metadata_with(config, request, &mut metadata).await.err().expect("a kind that is not supported");
    assert!(error.to_string().contains("not supported"), "{error}");
    let error = decrypt_object_meta_with(config, &[], BUCKET, OBJECT, &HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_of_the_client_is_checked_against_the_sealed_key_of_an_object_without_data() {
    let (config, key) = (config(), [6u8; 32]);
    let (metadata, encrypted) = stored(config, customer_headers(&key), b"data").await;
    let info = info_of(metadata, &encrypted);
    let options = ObjectOptions::default();
    check_ssec_read_key(&customer_headers(&key), &info, &options).expect("the right key");
    check_ssec_read_key(&copy_source_headers(&key), &info, &options).expect("the right key of a copy source");
    assert!(check_ssec_read_key(&customer_headers(&[1u8; 32]), &info, &options).is_err());
    assert!(check_ssec_read_key(&copy_source_headers(&[1u8; 32]), &info, &options).is_err());
    check_ssec_read_key(&no_headers(), &info, &options).expect("without a key there is nothing to check");
    check_ssec_read_key(&customer_headers(&[1u8; 32]), &info, &ObjectOptions { no_decryption: true, ..Default::default() }).expect("nothing is decrypted");
    check_ssec_read_key(&customer_headers(&[1u8; 32]), &info_of(HashMap::new(), b"data"), &options).expect("an object that is not sealed by the client");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_of_the_client_is_rotated_when_the_old_one_opens_the_object() {
    static OLD: [u8; 32] = [1u8; 32];
    static NEW: [u8; 32] = [2u8; 32];
    static WRONG: [u8; 32] = [8u8; 32];
    let config = config();
    let (mut metadata, encrypted) = stored(config, customer_headers(&OLD), b"rotate me").await;
    let rotate = |old_key: &'static [u8; 32], new_key: &'static [u8; 32]| RotateKeyRequest { old_key, new_key_id: "", new_key, bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::default() };
    let ctx = Ctx::background();

    let error = rotate_key(config, &ctx, rotate(&WRONG, &NEW), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crypto::SseError::InvalidCustomerKey), "{error}");
    let error = rotate_key(config, &ctx, rotate(&WRONG, &WRONG), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidSSEParameters), "equal keys that open nothing: {error}");
    let before = metadata.clone();
    rotate_key(config, &ctx, rotate(&OLD, &OLD), &mut metadata).await.expect("the same key is not a rotation");
    assert_eq!(metadata, before);
    rotate_key(config, &ctx, rotate(&OLD, &NEW), &mut metadata).await.expect("rotate");
    let read = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted.clone())), &customer_headers(&NEW), &source(&metadata)).await.unwrap();
    assert_eq!(read_all(read).unwrap(), b"rotate me");
    assert!(decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted)), &customer_headers(&OLD), &source(&metadata)).await.is_err(), "the old key is no longer the key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_key_of_a_server_sealed_object_is_rotated_to_the_default_key_or_to_a_named_one() {
    let config = config();
    let ctx = Ctx::background();
    let rotate = |kind: Option<&'static dyn crypto::Type>, new_key_id: &'static str, context: kms::Context| KeyRotation { old_key: &[], target_kind: kind, new_key_id, new_key: &[], bucket: BUCKET, object: OBJECT, replace_context: !context.is_empty(), crypto_ctx: context };
    let no_context = kms::Context::default;

    let (mut metadata, encrypted) = stored(config, kms_headers(KEY_ID, Some(r#"{"project":"alpha"}"#)), b"sealed by name").await;
    // SSE-KMS to SSE-KMS keeps the context the object had when none is given
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, no_context()), &mut metadata).await.expect("rotate to the same kind");
    assert!(crypto::S3KMS.is_encrypted(&metadata));
    let (_, _, _, stored_context) = crypto::S3KMS.parse_metadata(&metadata).unwrap();
    assert_eq!(stored_context.unwrap().get("project").map(String::as_str), Some("alpha"));
    // with a context of the caller
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, kms::Context::from([("team".to_string(), "blue".to_string())])), &mut metadata).await.expect("replace the context");
    let (_, _, _, stored_context) = crypto::S3KMS.parse_metadata(&metadata).unwrap();
    assert_eq!(stored_context.unwrap().get("team").map(String::as_str), Some("blue"));
    let read = decrypt_request_with_sequence_number_r(config, Box::new(Cursor::new(encrypted)), &no_headers(), &source(&metadata)).await.unwrap();
    assert_eq!(read_all(read).unwrap(), b"sealed by name");

    // SSE-KMS to SSE-S3 with the default key, and to a named key that does not exist
    rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut metadata).await.expect("to the default key");
    assert!(crypto::S3.is_encrypted(&metadata) && !crypto::S3KMS.is_encrypted(&metadata));
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3KMS), "no-such-key", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSKeyNotFound), "{error}");
    // rotating without a target keeps the kind; an SSE-C target is not one the server rotates to
    rotate_key_with_target_with(config, &ctx, rotate(None, "", no_context()), &mut metadata).await.expect("the kind of the object");
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::SSEC), "", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "{error}");

    // no KMS, and metadata that says nothing about the key
    let error = rotate_key_with_target_with(config_without_kms(), &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut metadata).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error}");
    let (mut named, _) = stored(config, kms_headers(KEY_ID, None), b"x").await;
    let error = rotate_key_with_target_with(config_without_kms(), &ctx, rotate(Some(&crypto::S3KMS), KEY_ID, no_context()), &mut named).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error}");
    let error = rotate_key_with_target_with(config, &ctx, rotate(Some(&crypto::S3), "", no_context()), &mut HashMap::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered), "{error}");
    // through the public entry point the kind of the object is the target
    let request = RotateKeyRequest { old_key: &[], new_key_id: KEY_ID, new_key: &[], bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::from([("a".to_string(), "b".to_string())]) };
    rotate_key(config, &ctx, request, &mut named).await.expect("rotate with a context");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_of_an_encrypted_object_is_unsealed_when_the_key_is_known_and_kept_otherwise() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0xabu8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: sealed.clone(), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(decrypt_e_tag(&key, &object).unwrap(), hex::encode(md5));
    assert!(decrypt_e_tag(&key, &ObjectInfo { e_tag: "zz".to_string(), ..Default::default() }).is_err(), "not hex");

    // an ETag of a multipart object (32 hex digits, a dash and the number of parts) is not sealed
    let multipart = |e_tag: &str| ObjectInfo { e_tag: e_tag.to_string(), ..Default::default() };
    let plain = "0123456789abcdef0123456789abcdef-3";
    assert_eq!(decrypt_e_tag(&key, &multipart(plain)).unwrap(), plain);
    for broken in ["0123456789abcdef0123456789abcdef-3-4", "0123456789abcdef-3", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz-3", "0123456789abcdef0123456789abcdef-x"] {
        assert!(s3lite_errkit::has(&decrypt_e_tag(&key, &multipart(broken)).unwrap_err(), &TamperError::ObjectTampered), "{broken}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_of_an_encrypted_object_is_read_back_by_the_headers_of_the_request_and_the_key_it_is_sealed_with() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0xabu8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: sealed.clone(), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };

    let headers = no_headers();
    assert_eq!(get_decrypted_e_tag(config, &headers, &object, false).await, hex::encode(md5), "an SSE-S3 object");
    let md5_of_content = ObjectInfo { e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..object.clone() };
    assert_eq!(get_decrypted_e_tag(config, &headers, &md5_of_content, false).await, md5_of_content.e_tag, "an ETag that is the MD5 of the content is returned");
    let mut multi = object.clone();
    multi.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    assert_eq!(get_decrypted_e_tag(config, &headers, &multi, false).await, sealed);
    assert_eq!(get_decrypted_e_tag(config_without_kms(), &headers, &object, false).await, sealed, "without the KMS the key is out of reach");
    let bad_copy_key = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256")]);
    assert_eq!(get_decrypted_e_tag(config, &bad_copy_key, &object, true).await, sealed, "a copy source key that cannot be parsed");
    let (ssec_metadata, _) = stored(config, customer_headers(&[1u8; 32]), b"x").await;
    let ssec = ObjectInfo { e_tag: format!("{}{}", "ab".repeat(8), "cd".repeat(16)), user_defined: ssec_metadata, ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &headers, &ssec, false).await, "cd".repeat(16), "the last 32 characters of the sealed ETag of an SSE-C object");

    assert_eq!(try_decrypt_e_tag(&key.0, &sealed, true), hex::encode(md5));
    assert_eq!(try_decrypt_e_tag(&key.0[..16], &sealed, true), sealed, "a short key opens nothing");
    assert_eq!(try_decrypt_e_tag(&key.0, "not hex", true), "not hex");
    assert_eq!(try_decrypt_e_tag(&key.0, &"ab".repeat(40), true), "ab".repeat(40), "bytes that are no sealed ETag");
    assert_eq!(try_decrypt_e_tag(&key.0, &format!("{}{}", "11".repeat(4), "cd".repeat(16)), false), "cd".repeat(16));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etags_and_sizes_of_a_listing_of_encrypted_objects_are_made_readable() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0x5au8; 16];
    let e_tag = hex::encode(key.seal_e_tag(&md5));
    let sealed = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), e_tag: e_tag.clone(), user_defined: metadata, size: 132, actual_size: Some(100), ..Default::default() };
    let plain = ObjectInfo { name: "plain".to_string(), e_tag: "0123456789abcdef0123456789abcdef".to_string(), size: 7, ..Default::default() };
    let (customer_metadata, _) = stored(config, customer_headers(&[1u8; 32]), b"x").await;
    let by_customer = ObjectInfo { name: "customer".to_string(), e_tag: e_tag.clone(), user_defined: customer_metadata, size: 50, actual_size: Some(10), ..Default::default() };

    let mut objects = vec![sealed.clone(), plain.clone(), by_customer];
    let cancel = tokio_util::sync::CancellationToken::new();
    decrypt_e_tags(&cancel, config.kms.as_ref().as_deref(), &mut objects).await.expect("decrypt the ETags");
    assert_eq!(objects[0].e_tag, hex::encode(md5));
    assert_eq!(objects[0].size, 100);
    assert_eq!((objects[1].e_tag.as_str(), objects[1].size), (plain.e_tag.as_str(), 7), "a plain object is left as it is");
    assert_eq!(objects[2].size, 10);

    let mut none: Vec<ObjectInfo> = Vec::new();
    decrypt_e_tags(&cancel, None, &mut none).await.unwrap();
    let mut without_key = vec![sealed.clone()];
    assert!(decrypt_e_tags(&cancel, None, &mut without_key).await.is_err(), "the KMS is needed for the object keys");
    let mut unreadable = vec![ObjectInfo { e_tag: "not-an-etag".to_string(), user_defined: objects[2].user_defined.clone(), size: 5, actual_size: Some(5), ..Default::default() }];
    assert!(decrypt_e_tags(&cancel, None, &mut unreadable).await.is_err());
}

/// A multipart object sealed by the KMS: its info, the encrypted stream of all parts and the plain content.
async fn sealed_object(config: &'static ConfigState, plain_sizes: &[usize]) -> (ObjectInfo, Vec<u8>, Vec<u8>) {
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let (mut parts, mut stream, mut plain) = (Vec::new(), Vec::new(), Vec::new());
    for (index, size) in plain_sizes.iter().enumerate() {
        let content: Vec<u8> = (0..*size).map(|offset| (offset + index) as u8).collect();
        let number = index + 1;
        let part_key = hmac_sha256(&key.0, &(number as u32).to_le_bytes());
        let reader: Box<dyn Read + Send> = sio::encrypt_reader(Cursor::new(content.clone()), sio::Config { key: part_key, min_version: sio::VERSION20, ..Default::default() }).unwrap();
        let encrypted = read_all(reader).unwrap();
        parts.push(ObjectPartInfo { number, size: encrypted.len() as i64, actual_size: *size as i64, ..Default::default() });
        stream.extend_from_slice(&encrypted);
        plain.extend_from_slice(&content);
    }
    metadata.insert(crypto::META_MULTIPART.to_string(), String::new());
    let info = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: stream.len() as i64, e_tag: "0123456789abcdef0123456789abcdef-2".to_string(), user_defined: metadata, parts, ..Default::default() };
    (info, stream, plain)
}

/// Reads with a buffer of `chunk` bytes until the end; a byte at a time stops after the first thousand bytes.
fn read_in_chunks(mut reader: impl Read, chunk: usize) -> Vec<u8> {
    let (mut read, mut buffer) = (Vec::new(), vec![0u8; chunk]);
    loop {
        let count = reader.read(&mut buffer).unwrap();
        if count == 0 || (chunk == 1 && read.len() > 1000) {
            break; // a byte at a time: the first thousand bytes are enough
        }
        read.extend_from_slice(&buffer[..count]);
    }
    read
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multipart_object_is_decrypted_part_by_part_whatever_the_size_of_the_reads() {
    fn blocks(info: &ObjectInfo) -> BlocksRequest<'_> {
        BlocksRequest { seq_number: 0, part_start: 0, object_info: info, copy_source: false }
    }
    let config = config();
    let (info, stream, plain) = sealed_object(config, &[70_000, 10, 130_000]).await;

    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &no_headers(), blocks(&info)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), plain);

    for chunk in [1usize, 777, 65_536, 100_000] {
        let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &no_headers(), blocks(&info)).await.unwrap();
        let read = read_in_chunks(reader, chunk);
        assert_eq!(read, plain[..read.len()], "reads of {chunk} bytes");
        if chunk != 1 {
            assert_eq!(read.len(), plain.len());
        }
    }

    // a range that starts in the second part
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(Some(&HTTPRangeSpec { is_suffix_length: false, start: 70_005, end: 70_008 }));
    assert!(error.is_none());
    assert_eq!((part_start, sequence, skip), (1, 0, 5));
    let tail = stream[offset as usize..(offset + length) as usize].to_vec();
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(tail)), &no_headers(), BlocksRequest { seq_number: sequence, part_start, object_info: &info, copy_source: false }).await.unwrap();
    let read = read_all(reader).unwrap();
    assert_eq!(read[skip as usize..skip as usize + 4], plain[70_005..70_009]);

    // a truncated stream is an error, and after the last part the reader keeps returning the end of the data
    let cut = stream[..stream.len() - 5].to_vec();
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(cut)), &no_headers(), blocks(&info)).await.unwrap();
    assert!(read_all(reader).is_err());
    let mut reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream)), &no_headers(), blocks(&info)).await.unwrap();
    let mut sink = Vec::new();
    reader.read_to_end(&mut sink).unwrap();
    assert_eq!(reader.read(&mut [0u8; 8]).unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multipart_object_of_the_client_key_and_a_single_part_copy_source_are_decrypted_with_the_right_keys() {
    let (config, key) = (config(), [4u8; 32]);
    let mut metadata = HashMap::new();
    let object_key = sealing_key(config, &crypto::SSEC, &mut metadata).await;
    metadata.insert(crypto::META_MULTIPART.to_string(), String::new());
    let content = vec![9u8; 1000];
    let part_key = hmac_sha256(&object_key.0, &1u32.to_le_bytes());
    let reader: Box<dyn Read + Send> = sio::encrypt_reader(Cursor::new(content.clone()), sio::Config { key: part_key, min_version: sio::VERSION20, ..Default::default() }).unwrap();
    let stream = read_all(reader).unwrap();
    let parts = vec![ObjectPartInfo { number: 1, size: stream.len() as i64, actual_size: 1000, ..Default::default() }];
    let info = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: stream.len() as i64, e_tag: "0123456789abcdef0123456789abcdef-1".to_string(), user_defined: metadata, parts, ..Default::default() };
    let request = |copy_source| BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source };

    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &customer_headers(&key), request(false)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content);
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &copy_source_headers(&key), request(true)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content, "the source of a copy has its own key headers");
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &customer_headers(&key), request(true)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content, "a copy without source key headers falls back to the key of the request");
    assert!(decrypt_blocks_request_r(config, Box::new(Cursor::new(stream)), &no_headers(), request(false)).await.is_err(), "no key");

    // a single part object read as the source of a copy
    let (single_metadata, single) = stored(config, customer_headers(&key), b"single part").await;
    let single_info = info_of(single_metadata, &single);
    let copy = BlocksRequest { seq_number: 0, part_start: 0, object_info: &single_info, copy_source: true };
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(single)), &copy_source_headers(&key), copy).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), b"single part");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_range_of_the_encrypted_stream_that_holds_a_range_of_the_object_is_computed_per_part() {
    let config = config();
    let (info, _, _) = sealed_object(config, &[200_000, 100_000]).await;
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(None);
    assert!(error.is_none());
    assert_eq!((offset, length, skip, sequence, part_start), (0, info.size, 0, 0, 0));

    // inside the first part, from the third package of 64 KiB on
    let range = HTTPRangeSpec { is_suffix_length: false, start: 140_000, end: 150_000 };
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(Some(&range));
    assert!(error.is_none());
    assert_eq!((part_start, sequence, skip), (0, 2, 140_000 - 2 * 65_536));
    assert_eq!(offset, 2 * (65_536 + 32));
    assert_eq!(length, 65_536 + 32);

    // from the first part into the second, and the last bytes of the object
    let across = HTTPRangeSpec { is_suffix_length: false, start: 199_990, end: 200_010 };
    let (_, _, _, _, part_start, error) = info.get_decrypted_range(Some(&across));
    assert!(error.is_none());
    assert_eq!(part_start, 0);
    let last = HTTPRangeSpec { is_suffix_length: true, start: -10, end: -1 };
    let (_, length, _, _, part_start, error) = info.get_decrypted_range(Some(&last));
    assert!(error.is_none());
    assert_eq!(part_start, 1);
    assert!(length > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_that_no_encryption_could_have_produced_has_no_encrypted_range() {
    let config = config();
    let (info, _, _) = sealed_object(config, &[200_000, 100_000]).await;
    let range = HTTPRangeSpec { is_suffix_length: false, start: 140_000, end: 150_000 };

    let (_, _, _, _, _, error) = ObjectInfo { size: 100, ..Default::default() }.get_decrypted_range(None);
    assert!(error.is_some(), "an object that is not encrypted has no encrypted range");
    let mut broken = info.clone();
    broken.parts[0].size = 10;
    let (_, _, _, _, part_start, error) = broken.get_decrypted_range(Some(&range));
    assert!(error.is_none() && part_start == 0, "parts that no encryption could produce are not parts: the stream is read as a whole");
    let mut single = info_of(info.user_defined.clone(), &[0u8; 100]);
    single.user_defined.remove(crypto::META_MULTIPART);
    single.size = 3;
    let (_, _, _, _, _, error) = single.get_decrypted_range(Some(&range));
    assert!(error.is_some(), "a size no encryption could produce");

    assert_eq!(ObjectInfo { size: 100, ..Default::default() }.encrypted_size(), 132);
    assert_eq!(ObjectInfo { size: 0, ..Default::default() }.encrypted_size(), 0);
}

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
    let (server_metadata, server_data) = stored(config, s3_headers(), b"server sealed").await;
    let mut server = info_of(server_metadata, &server_data);
    server.e_tag = "0123456789abcdef0123456789abcdef-5".to_string();
    let (_, error) = decrypt_object_info(env, &mut server.clone(), Some(&get(customer_headers(&key)))).await;
    assert!(s3lite_errkit::has(&error.unwrap(), &EncryptionError::EncryptedObject), "a key of the client for an object the server sealed");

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
