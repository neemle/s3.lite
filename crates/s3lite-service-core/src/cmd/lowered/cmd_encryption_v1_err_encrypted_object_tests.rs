use super::*;
use base64::Engine;
use md5::Digest as _;

const OLD_KEY: [u8; 32] = [1; 32];
const NEW_KEY: [u8; 32] = [2; 32];

fn ssec_metadata(client_key: &[u8; 32]) -> HashMap<String, String> {
    let object_key = crypto::generate_key(client_key, None);
    let sealed = object_key.seal(client_key, crypto::generate_iv(None), &crypto::SSEC.string(), crypto::ObjectPath { bucket: "bucket", object: "key" });
    crypto::SSEC.create_metadata(None, &sealed)
}

fn rotation<'a>(old_key: &'a [u8; 32], new_key: &'a [u8; 32]) -> KeyRotation<'a> {
    KeyRotation { old_key, target_kind: None, new_key_id: "", new_key, bucket: "bucket", object: "key", crypto_ctx: kms::Context::default(), replace_context: false }
}

#[test]
fn byte_strings_are_equal_only_when_they_are_of_one_length_and_one_content() {
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"abcd"), "a longer string is no equal one");
}

#[test]
fn the_key_of_an_ssec_object_is_rotated_to_a_new_key_and_the_refusals_are_the_ones_of_aws() {
    let mut metadata = ssec_metadata(&OLD_KEY);
    let before = metadata.clone();

    // a wrong old key is access denied; the same wrong key twice is an invalid parameter
    let wrong = [9u8; 32];
    let denied = rotation(&wrong, &NEW_KEY).rotate_ssec(&mut metadata).unwrap_err();
    assert!(s3lite_errkit::has(&denied, &crypto::SseError::InvalidCustomerKey));
    let same_wrong = rotation(&wrong, &wrong).rotate_ssec(&mut metadata).unwrap_err();
    assert!(s3lite_errkit::has(&same_wrong, &EncryptionError::InvalidSSEParameters));
    assert_eq!(metadata, before, "a refused rotation changes nothing");

    // the same right key with the latest seal algorithm leaves the metadata as it is
    rotation(&OLD_KEY, &OLD_KEY).rotate_ssec(&mut metadata).unwrap();
    assert_eq!(metadata, before);
    // another key seals it again
    rotation(&OLD_KEY, &NEW_KEY).rotate_ssec(&mut metadata).unwrap();
    assert_ne!(metadata, before);
    rotation(&NEW_KEY, &OLD_KEY).rotate_ssec(&mut metadata).unwrap();
}

#[test]
fn the_headers_of_an_ssec_request_are_refused_beside_an_sse_s3_request_or_an_sse_s3_object_and_taken_alone() {
    let key = base64::engine::general_purpose::STANDARD.encode(OLD_KEY);
    let md5 = base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(OLD_KEY));
    let headers = |prefix: &str, extra: &[(&str, &str)]| {
        let mut map = ::http::HeaderMap::new();
        for (name, value) in [("algorithm", "AES256"), ("key", key.as_str()), ("key-MD5", md5.as_str())] {
            map.insert(::http::HeaderName::from_bytes(format!("{prefix}-customer-{name}").as_bytes()).unwrap(), value.parse().unwrap());
        }
        for (name, value) in extra {
            map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        map
    };
    let ssec = "x-amz-server-side-encryption";
    let copy = "x-amz-copy-source-server-side-encryption";
    assert_eq!(parse_sse_customer_header(&headers(ssec, &[])).unwrap(), OLD_KEY.to_vec());
    assert!(s3lite_errkit::has(&parse_sse_customer_header(&headers(ssec, &[("x-amz-server-side-encryption", "AES256")])).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));
    assert!(parse_sse_customer_header(&::http::HeaderMap::new()).is_err());

    assert_eq!(parse_sse_copy_customer_request(&headers(copy, &[]), &HashMap::new()).unwrap(), OLD_KEY.to_vec());
    let s3_object = HashMap::from([(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string())]);
    assert!(s3lite_errkit::has(&parse_sse_copy_customer_request(&headers(copy, &[]), &s3_object).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));
}

const KEY_ID: &str = "test-key";

fn app_with_kms() -> &'static crate::cmd::AppState {
    let app: &'static crate::cmd::AppState = Box::leak(Box::new(crate::cmd::AppState::new()));
    app.cells.cfg.kms.svc_set(Some(std::sync::Arc::new(*kms::new_builtin(KEY_ID, &[7u8; 32]).expect("the built-in KMS"))));
    app
}

fn bucket_object_context() -> kms::Context {
    kms::Context::from([("bucket".to_string(), "bucket/key".to_string())])
}

/// The metadata of an object that is sealed with the key of the KMS: SSE-S3 or SSE-KMS (with the context).
async fn sealed_with_kms(app: &'static crate::cmd::AppState, kms_kind: bool, context: &kms::Context) -> HashMap<String, String> {
    let manager = app.host_ports().kms.kms().unwrap();
    let mut associated_data = context.clone();
    associated_data.0.insert("bucket".to_string(), "bucket/key".to_string());
    let key = manager.generate_key(&mut kms::GenerateKeyRequest { name: KEY_ID.to_string(), associated_data, ..Default::default() }).await.unwrap();
    let object_key = crypto::generate_key(&key.plaintext, None);
    if kms_kind {
        let sealed = object_key.seal(&key.plaintext, crypto::generate_iv(None), &crypto::S3KMS.string(), crypto::ObjectPath { bucket: "bucket", object: "key" });
        crypto::S3KMS.create_metadata(None, crypto::KmsDataKey { key_id: &key.key_id, ciphertext: &key.ciphertext }, &sealed, context)
    } else {
        let sealed = object_key.seal(&key.plaintext, crypto::generate_iv(None), &crypto::S3.string(), crypto::ObjectPath { bucket: "bucket", object: "key" });
        crypto::S3.create_metadata(None, &key.key_id, &key.ciphertext, &sealed)
    }
}

fn kms_rotation<'a>(target: Option<&'static dyn crypto::Type>, new_key_id: &'a str, context: kms::Context) -> KeyRotation<'a> {
    KeyRotation { old_key: &[], target_kind: target, new_key_id, new_key: &[], bucket: "bucket", object: "key", crypto_ctx: context, replace_context: false }
}

#[tokio::test]
async fn an_object_of_the_kms_is_rotated_to_the_default_key_or_to_a_named_key_and_keeps_its_context_unless_given_another() {
    let app = app_with_kms();
    let config = app.host_ports();
    let ctx = Ctx::background();
    let sealed_key = |metadata: &HashMap<String, String>, name: &str| metadata.get(name).cloned();

    // SSE-S3 to SSE-S3 (the kind of the object is the target)
    let mut metadata = sealed_with_kms(app, false, &kms::Context::default()).await;
    let before = sealed_key(&metadata, crypto::META_SEALED_KEY_S3);
    rotate_key_with_target_with(config, &ctx, kms_rotation(None, "", kms::Context::default()), &mut metadata).await.unwrap();
    assert_ne!(sealed_key(&metadata, crypto::META_SEALED_KEY_S3), before);
    // SSE-S3 to SSE-KMS with a key that exists, and to one that does not
    rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3KMS), KEY_ID, bucket_object_context()), &mut metadata).await.unwrap();
    assert!(metadata.contains_key(crypto::META_SEALED_KEY_KMS));
    let mut again = sealed_with_kms(app, false, &kms::Context::default()).await;
    let missing = rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3KMS), "no-such-key", bucket_object_context()), &mut again).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &EncryptionError::KMSKeyNotFound));

    // SSE-KMS keeps the context it has when the rotation gives none, and a context that is given replaces it
    let stored = kms::Context::from([("project".to_string(), "x".to_string())]);
    let mut kms_object = sealed_with_kms(app, true, &stored).await;
    rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3KMS), KEY_ID, kms::Context::default()), &mut kms_object).await.unwrap();
    assert_eq!(crypto::S3KMS.parse_metadata(&kms_object).unwrap().3.map(|context| context.0), Some(stored.0.clone()), "the context of the object is kept");
    let replacing = KeyRotation { replace_context: true, ..kms_rotation(Some(&crypto::S3KMS), KEY_ID, kms::Context::from([("other".to_string(), "y".to_string())])) };
    rotate_key_with_target_with(config, &ctx, replacing, &mut kms_object).await.unwrap();
    rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3), "", kms::Context::default()), &mut kms_object).await.unwrap();
    assert!(crypto::S3.is_encrypted(&kms_object), "an SSE-KMS object that is rotated to SSE-S3 is one");
}

#[tokio::test]
async fn an_object_whose_metadata_or_key_is_not_to_be_trusted_or_a_node_without_kms_cannot_be_rotated() {
    let app = app_with_kms();
    let config = app.host_ports();
    let ctx = Ctx::background();

    // sealed metadata that is cut short, for either kind
    for (marker, kind) in [(crypto::META_SEALED_KEY_S3, None), (crypto::META_SEALED_KEY_KMS, Some(&crypto::S3KMS as &'static dyn crypto::Type))] {
        let mut broken = HashMap::from([(marker.to_string(), "sealed".to_string())]);
        assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(kind, KEY_ID, kms::Context::default()), &mut broken).await.is_err());
    }
    // an object key that no KMS key opens: another KMS holds another secret
    let mut foreign = sealed_with_kms(app, false, &kms::Context::default()).await;
    let other = {
        let state: &'static crate::cmd::AppState = Box::leak(Box::new(crate::cmd::AppState::new()));
        state.cells.cfg.kms.svc_set(Some(std::sync::Arc::new(*kms::new_builtin(KEY_ID, &[8u8; 32]).unwrap())));
        state
    };
    assert!(rotate_key_with_target_with(other.host_ports(), &ctx, kms_rotation(None, "", kms::Context::default()), &mut foreign).await.is_err());
    let mut foreign_kms = sealed_with_kms(app, true, &kms::Context::default()).await;
    assert!(rotate_key_with_target_with(other.host_ports(), &ctx, kms_rotation(None, "", kms::Context::default()), &mut foreign_kms).await.is_err());

    // a node without a KMS, an object that is not encrypted, and a target that is no kind of the KMS
    let bare: &'static crate::cmd::AppState = Box::leak(Box::new(crate::cmd::AppState::new()));
    let mut sealed = sealed_with_kms(app, false, &kms::Context::default()).await;
    let error = rotate_key_with_target_with(bare.host_ports(), &ctx, kms_rotation(None, "", kms::Context::default()), &mut sealed).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured));
    let mut sealed_kms = sealed_with_kms(app, true, &kms::Context::default()).await;
    let error = rotate_key_with_target_with(bare.host_ports(), &ctx, kms_rotation(None, "", kms::Context::default()), &mut sealed_kms).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured));
    let mut plain = HashMap::new();
    assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(None, "", kms::Context::default()), &mut plain).await.is_err());
    let mut wrong_target = sealed_with_kms(app, false, &kms::Context::default()).await;
    assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::SSEC), "", kms::Context::default()), &mut wrong_target).await.is_err());
}

fn app_with_faulty_kms() -> (&'static crate::cmd::AppState, s3lite_testkit::kms_faults::KmsFaults) {
    let app: &'static crate::cmd::AppState = Box::leak(Box::new(crate::cmd::AppState::new()));
    let (kms, faults) = s3lite_testkit::kms_faults::faulty_kms(KEY_ID).expect("the faulty KMS");
    app.cells.cfg.kms.svc_set(Some(kms));
    (app, faults)
}

#[tokio::test]
async fn a_rotation_meets_a_kms_that_fails_and_sealed_keys_that_were_tampered_with() {
    use s3lite_testkit::kms_faults::KmsFaults;
    let (app, faults) = app_with_faulty_kms();
    let config = app.host_ports();
    let ctx = Ctx::background();

    // the KMS gives no key for the new seal: the default key, and a named one
    let mut sealed = sealed_with_kms(app, false, &kms::Context::default()).await;
    KmsFaults::set(&faults.generate_key, true);
    assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(None, "", kms::Context::default()), &mut sealed.clone()).await.is_err());
    assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3KMS), KEY_ID, bucket_object_context()), &mut sealed).await.is_err());
    KmsFaults::set(&faults.generate_key, false);

    // a sealed key that was changed on the way is no key the KMS key opens
    let mut tampered = sealed_with_kms(app, false, &kms::Context::default()).await;
    let value = tampered.get_mut(crypto::META_SEALED_KEY_S3).expect("the sealed key");
    let first = if value.starts_with('A') { "B" } else { "A" };
    value.replace_range(..1, first);
    assert!(rotate_key_with_target_with(config, &ctx, kms_rotation(None, "", kms::Context::default()), &mut tampered).await.is_err());

    // an object of the KMS keeps the context it has when the rotation to a key of the KMS brings one of its own: the one given
    let stored = kms::Context::from([("project".to_string(), "x".to_string())]);
    let mut kms_object = sealed_with_kms(app, true, &stored).await;
    let given = kms::Context::from([("other".to_string(), "y".to_string())]);
    rotate_key_with_target_with(config, &ctx, kms_rotation(Some(&crypto::S3KMS), KEY_ID, given.clone()), &mut kms_object).await.unwrap();
    assert_eq!(crypto::S3KMS.parse_metadata(&kms_object).unwrap().3.map(|context| context.0), Some(given.0));
}

#[test]
fn the_keys_of_the_ssec_object_that_cannot_be_read_or_that_were_requested_beside_the_kms_are_refused() {
    let headers_of = |pairs: &[(&str, &str)]| {
        let mut map = ::http::HeaderMap::new();
        for (name, value) in pairs {
            map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        map
    };
    // SSE-S3 asked for alone is no SSE-C key to parse; the copy of an SSE-S3 object without a key of the copy source
    assert!(parse_sse_customer_header(&headers_of(&[("x-amz-server-side-encryption", "AES256")])).is_err());
    let s3_object = HashMap::from([(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string())]);
    assert!(parse_sse_copy_customer_request(&headers_of(&[]), &s3_object).is_err());
    // metadata without the sealed key of the client
    let mut empty = HashMap::new();
    assert!(rotation(&OLD_KEY, &NEW_KEY).rotate_ssec(&mut empty).is_err());
}
