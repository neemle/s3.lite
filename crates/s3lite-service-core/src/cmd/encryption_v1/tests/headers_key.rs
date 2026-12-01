use crate::cmd::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use s3lite_sio as sio;
use md5::Digest as _;
use std::sync::Arc;
use crate::cmd::{AppState, DecryptSource, ENCRYPT_BUFFER_THRESHOLD, EncryptionError, KeyRotation, ObjRef, ReqHead, RotateKeyRequest, SealRequest, check_ssec_read_key, decrypt_copy_request_r, decrypt_object_meta_with, decrypt_request_with_sequence_number_r, encrypt_request, new_encrypt_metadata_with, rotate_key, rotate_key_with_target_with, set_encryption_metadata};
use anyhow::Error;
use s3lite_types::cmd::ObjectInfo;
use std::collections::HashMap;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_crypto::internal::{crypto, kms};
use md5::Md5;
use s3lite_ctx::Ctx;
use std::io::{Cursor, Read};
use crate::cmd::encryption_v1::tests::constants::{BUCKET, KEY_ID, OBJECT};

pub(super) fn config() -> HostPorts<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin(KEY_ID, &[7u8; 32]).expect("a builtin key")));
    app.host_ports()
}

pub(super) fn config_without_kms() -> HostPorts<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.host_ports()
}

pub(super) fn headers_of(pairs: &[(&str, &str)]) -> ::http::HeaderMap {
    let mut headers = ::http::HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(::http::HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).unwrap(), value.parse().unwrap());
    }
    headers
}

fn encoded(key: &[u8; 32]) -> (String, String) {
    (base64::engine::general_purpose::STANDARD.encode(key), base64::engine::general_purpose::STANDARD.encode(Md5::digest(key)))
}

pub(super) fn customer_headers(key: &[u8; 32]) -> ::http::HeaderMap {
    let (key, digest) = encoded(key);
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &key), (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &digest)])
}

pub(super) fn copy_source_headers(key: &[u8; 32]) -> ::http::HeaderMap {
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

pub(super) fn s3_headers() -> ::http::HeaderMap {
    headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])
}

pub(super) fn request(method: ::http::Method, headers: ::http::HeaderMap, content_length: i64) -> ReqHead {
    let mut head = ReqHead::new(&method, &"/bkt/dir/obj".parse().unwrap(), &headers, "127.0.0.1:1", false);
    head.content_length = content_length;
    head
}

pub(super) fn read_all(mut reader: Box<dyn Read + Send>) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data)?;
    Ok(data)
}

/// The object a PUT with these headers stores: its metadata and the encrypted bytes.
pub(super) async fn stored(config: HostPorts<'static>, headers: ::http::HeaderMap, plain: &[u8]) -> (HashMap<String, String>, Vec<u8>) {
    let mut metadata = HashMap::new();
    let head = request(::http::Method::PUT, headers, plain.len() as i64);
    let (reader, _) = encrypt_request((config, &Ctx::background()), Box::new(Cursor::new(plain.to_vec())), &head, ObjRef { bucket: BUCKET, object: OBJECT }, &mut metadata).await.expect("encrypt");
    (metadata, read_all(reader).unwrap())
}

async fn stored_error(config: HostPorts<'static>, headers: ::http::HeaderMap) -> Error {
    let mut metadata = HashMap::new();
    let head = request(::http::Method::PUT, headers, 10);
    encrypt_request((config, &Ctx::background()), Box::new(Cursor::new(vec![1u8; 10])), &head, ObjRef { bucket: BUCKET, object: OBJECT }, &mut metadata).await.err().expect("the object cannot be sealed")
}

pub(super) fn info_of(metadata: HashMap<String, String>, encrypted: &[u8]) -> ObjectInfo {
    ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: encrypted.len() as i64, user_defined: metadata, e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..Default::default() }
}

fn source(metadata: &HashMap<String, String>) -> DecryptSource<'_> {
    DecryptSource { object: ObjectRef::new(BUCKET, OBJECT), seq_number: 0, metadata }
}

pub(super) fn no_headers() -> ::http::HeaderMap {
    ::http::HeaderMap::new()
}

pub(super) async fn sealing_key(config: HostPorts<'static>, kind: &'static dyn crypto::Type, metadata: &mut HashMap<String, String>) -> crypto::ObjectKey {
    new_encrypt_metadata_with(config, SealRequest { kind: Some(kind), key_id: "", key: &[4u8; 32], bucket: BUCKET, object: OBJECT, crypto_ctx: kms::Context::default() }, metadata).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn object_information_uses_the_host_key_to_unseal_stored_checksum_metadata() {
    use s3lite_types::cmd::MetaDecrypter;

    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let info = info_of(metadata, &[]);
    let serialized_checksum = b"stored-digest";
    let sealed = metadata_encrypter(key)("object-checksum", serialized_checksum);
    let plain = HostDecrypter(config).decrypt_object_meta(&info, &[], "object-checksum", sealed).unwrap();
    assert_eq!(plain, serialized_checksum);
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
    assert!(decrypt_copy_request_r(config, Box::new(Cursor::new(encrypted.clone())), &copy_source_headers(&[9u8; 32]), &source(&metadata)).await.is_err());

    let headers = copy_source_headers(&key);
    let (mut attach, offset, length) = new_get_object_reader(config, None, info_of(metadata, &encrypted), &ObjectOptions::default(), &headers).await.unwrap();
    assert_eq!((offset, length), (0, encrypted.len() as i64));
    let mut reader = attach(Box::new(Cursor::new(encrypted)), &headers, Vec::new()).await.unwrap();
    let mut copied = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut copied).await.unwrap();
    assert_eq!(copied, plain);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn restore_and_replication_can_read_the_stored_ciphertext_without_a_customer_key() {
    let host = config();
    let (metadata, encrypted) = stored(host, customer_headers(&[3; 32]), b"retained customer record").await;
    let object = info_of(metadata, &encrypted);
    let restore = ObjectOptions {
        transition: s3lite_ports::cmd::TransitionOptions { restore_request: Some(Default::default()), ..Default::default() },
        ..Default::default()
    };
    let replica = ObjectOptions { no_decryption: true, ..Default::default() };
    for options in [restore, replica] {
        let headers = no_headers();
        let (mut attach, offset, length) = new_get_object_reader(host, None, object.clone(), &options, &headers).await.unwrap();
        assert_eq!((offset, length), (0, encrypted.len() as i64));
        let mut reader = attach(Box::new(Cursor::new(encrypted.clone())), &headers, Vec::new()).await.unwrap();
        let mut data = Vec::new();
        tokio::io::AsyncReadExt::read_to_end(&mut reader.reader, &mut data).await.unwrap();
        assert_eq!(data, encrypted);
    }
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

#[tokio::test]
async fn rotating_a_legacy_customer_seal_with_the_same_key_upgrades_it() {
    use sha2::{Digest, Sha256};

    let customer_key = [7u8; 32];
    let object_key = [8u8; 32];
    let iv = [9u8; 32];
    let mut digest = Sha256::new();
    digest.update(customer_key);
    digest.update(iv);
    let mut legacy_seal = Vec::new();
    s3lite_sio::encrypt(
        &mut legacy_seal,
        &mut Cursor::new(object_key),
        s3lite_sio::Config {
            min_version: s3lite_sio::VERSION10,
            max_version: s3lite_sio::VERSION10,
            key: digest.finalize().to_vec(),
            ..Default::default()
        },
    ).unwrap();
    let base64 = base64::engine::general_purpose::STANDARD;
    let mut metadata = HashMap::from([
        (crypto::META_IV.into(), base64.encode(iv)),
        (crypto::META_ALGORITHM.into(), crypto::INSECURE_SEAL_ALGORITHM.into()),
        (crypto::META_SEALED_KEY_SSEC.into(), base64.encode(legacy_seal)),
    ]);
    rotate_key(config(), &Ctx::background(), RotateKeyRequest {
        old_key: &customer_key,
        new_key: &customer_key,
        new_key_id: "",
        bucket: BUCKET,
        object: OBJECT,
        crypto_ctx: kms::Context::default(),
    }, &mut metadata).await.unwrap();

    let sealed = crypto::SSEC.parse_metadata(&metadata).unwrap();
    assert_eq!(sealed.algorithm, crypto::SEAL_ALGORITHM);
    let mut unsealed = crypto::ObjectKey::default();
    unsealed.unseal(&customer_key, &sealed, "SSE-C", crypto::ObjectPath { bucket: BUCKET, object: OBJECT }).unwrap();
    assert_eq!(unsealed.0, object_key);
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
