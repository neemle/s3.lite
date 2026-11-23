//! The completion of an upload that is encrypted: the object key of the upload is opened (with the key of the customer, or
//! with the KMS) so the checksum of the object is stored sealed, and a key that is missing or wrong refuses the completion.
use crate::drive_set::DriveSet;
use crate::parts::{BUCKET, checksum_of, complete, named, open_upload, pattern, put_part};
use s3lite_crypto::internal::crypto::Type;
use s3lite_iam::AuthPorts;
use s3lite_notify::internal::event::target;
use s3lite_ports::cmd::engine_vocab::ObjectMetaEncryptFn;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{EncryptionError, done, set_encryption_metadata};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::KmsAccess;
use s3lite_types::cmd::{CompletePart, HTTPRangeSpecMethods};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::crypto::{self, Type as _};
use s3lite_services::internal::{hash, kms};
use std::collections::HashMap;
use std::sync::Arc;

const KEY_ID: &str = "key-1";

/// The metadata an SSE-C upload of the object carries: the object key sealed with the key of the customer.
fn customer_metadata(customer_key: &[u8], object: &str) -> HashMap<String, String> {
    let object_key = crypto::generate_key(customer_key, None);
    let sealed = object_key.seal(customer_key, [9u8; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: BUCKET, object });
    crypto::SSEC.create_metadata(None, &sealed)
}

/// What a request that carries the key of the customer hands to the completion.
fn customer_key_of(key: &[u8]) -> ObjectMetaEncryptFn {
    let key = key.to_vec();
    Arc::new(move |base: &str, _data: &[u8]| if base.is_empty() { key.clone() } else { Vec::new() })
}

fn install_kms(set: &DriveSet) {
    let builtin = kms::new_builtin(KEY_ID, &[7u8; 32]).expect("builtin kms");
    set.server.app.cells.cfg.kms.svc_set(Some(Arc::new(*builtin)));
}

/// The metadata an upload carries when it is sealed by the KMS: SSE-S3 (`aws:kms` false) or the named key.
async fn kms_metadata(set: &DriveSet, object: &str, with_key_id: bool) -> HashMap<String, String> {
    let mut headers = http::HeaderMap::new();
    if with_key_id {
        headers.insert("x-amz-server-side-encryption", "aws:kms".parse().unwrap());
        headers.insert("x-amz-server-side-encryption-aws-kms-key-id", KEY_ID.parse().unwrap());
    } else {
        headers.insert("x-amz-server-side-encryption", "AES256".parse().unwrap());
    }
    let target = format!("/{BUCKET}/{object}").parse::<http::Uri>().unwrap();
    let head = ReqHead::new(&http::Method::PUT, &target, &headers, "10.0.0.1:1234", false);
    let mut metadata = HashMap::new();
    set_encryption_metadata(set.server.app.host_ports(), &head, BUCKET, object, &mut metadata).await.expect("sealed metadata");
    metadata
}

fn composite_blob(parts: &[&hash::Checksum]) -> Vec<u8> {
    let combined: Vec<u8> = parts.iter().flat_map(|part| part.raw.clone()).collect();
    let kind = hash::CHECKSUM_CRC32 | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
    hash::new_checksum_from_data(kind, &combined).expect("checksum").append_to(Vec::new(), Some(&combined))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_checksum_of_an_upload_sealed_with_a_customer_key_is_stored_sealed_and_needs_that_key() {
    let set = DriveSet::start("lg-sealed-customer").await;
    let customer_key = vec![0x42u8; 32];
    let data = pattern(2000, 1);
    let crc = checksum_of(hash::CHECKSUM_CRC32, &data);
    let options = ObjectOptions { user_defined: customer_metadata(&customer_key, "obj"), want_checksum: Some(hash::Checksum { type_: hash::CHECKSUM_CRC32, ..Default::default() }), ..Default::default() };
    let upload_id = open_upload(&set, "obj", options).await;
    let part = put_part(&set, ("obj", &upload_id), 1, &data, Some(&crc)).await;
    let parts = [CompletePart { checksum_crc32: crc.encoded.clone(), ..named(&part) }];

    let without_key = complete(&set, "obj", &upload_id, &parts, ObjectOptions::default()).await.unwrap_err();
    assert!(matches!(s3lite_errkit::find::<_, crypto::SseError>(&without_key), Some(crypto::SseError::MissingCustomerKey)), "{without_key}");
    let short_key = ObjectOptions { encrypt_fn: Some(customer_key_of(&customer_key[..16])), ..Default::default() };
    let refused = complete(&set, "obj", &upload_id, &parts, short_key).await.unwrap_err();
    assert!(matches!(s3lite_errkit::find::<_, crypto::SseError>(&refused), Some(crypto::SseError::InvalidCustomerKey)), "{refused}");
    let other_key = ObjectOptions { encrypt_fn: Some(customer_key_of(&[0x43u8; 32])), ..Default::default() };
    let wrong = complete(&set, "obj", &upload_id, &parts, other_key).await.unwrap_err();
    assert!(!wrong.to_string().is_empty(), "the object key does not open with another key of the customer");

    let right = ObjectOptions { encrypt_fn: Some(customer_key_of(&customer_key)), ..Default::default() };
    let done = complete(&set, "obj", &upload_id, &parts, right).await.expect("the key of the customer opens the upload");
    let plain = composite_blob(&[&crc]);
    assert!(done.checksum.len() > plain.len() && done.checksum != plain, "the checksum is stored under the object key, not in the clear");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uploads_sealed_by_the_kms_complete_and_a_kms_that_is_gone_refuses_the_completion() {
    let set = DriveSet::start("lg-sealed-kms").await;
    install_kms(&set);
    let data = pattern(1500, 2);
    let crc = checksum_of(hash::CHECKSUM_CRC32, &data);
    let checksum = Some(hash::Checksum { type_: hash::CHECKSUM_CRC32, ..Default::default() });

    for (object, with_key_id) in [("sse-s3", false), ("sse-kms", true)] {
        let options = ObjectOptions { user_defined: kms_metadata(&set, object, with_key_id).await, want_checksum: checksum.clone(), ..Default::default() };
        let upload_id = open_upload(&set, object, options).await;
        let part = put_part(&set, (object, &upload_id), 1, &data, Some(&crc)).await;
        let parts = [CompletePart { checksum_crc32: crc.encoded.clone(), ..named(&part) }];
        let done = complete(&set, object, &upload_id, &parts, ObjectOptions::default()).await.unwrap_or_else(|error| panic!("{object}: {error}"));
        assert_eq!(done.size, data.len() as i64, "{object}");
        assert!(!done.checksum.is_empty(), "{object} keeps the checksum of the object");
    }

    let options = ObjectOptions { user_defined: kms_metadata(&set, "orphan", false).await, ..Default::default() };
    let upload_id = open_upload(&set, "orphan", options).await;
    let part = put_part(&set, ("orphan", &upload_id), 1, &data, None).await;
    set.server.app.cells.cfg.kms.svc_set(None);
    let refused = complete(&set, "orphan", &upload_id, &[named(&part)], ObjectOptions::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &EncryptionError::KMSNotConfigured), "{refused}");
}
