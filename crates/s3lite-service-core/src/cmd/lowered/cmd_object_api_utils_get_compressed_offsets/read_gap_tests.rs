//! The reads of objects whose stored form cannot be read: an unknown compression scheme, the part of an encrypted object whose
//! size is no ciphertext size, a compressed object that has lost its size.
use super::*;
use crate::cmd::{AppState, HostPorts};
use s3lite_crypto::internal::crypto;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::collections::HashMap;

fn config() -> HostPorts<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.host_ports()
}

fn compressed_by(scheme: &str, size: i64) -> ObjectInfo {
    ObjectInfo { size, user_defined: HashMap::from([(format!("{RESERVED_METADATA_PREFIX}compression"), scheme.to_string())]), ..Default::default() }
}

#[tokio::test]
async fn an_object_compressed_by_an_unknown_scheme_cannot_be_read() {
    let object = compressed_by("no-such-scheme", 10);
    let options = ObjectOptions::default();
    assert!(stored_form(&object, &options).is_err());
    assert!(new_get_object_reader(config(), None, object, &options, &::http::HeaderMap::new()).await.is_err());
}

#[tokio::test]
async fn a_compressed_object_that_lost_its_size_cannot_be_planned() {
    let object = compressed_by(s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2, 10);
    assert!(new_get_object_reader(config(), None, object, &ObjectOptions::default(), &::http::HeaderMap::new()).await.is_err());
}

#[tokio::test]
async fn the_part_of_an_encrypted_object_whose_size_is_no_ciphertext_size_is_tampered() {
    let part = ObjectPartInfo { number: 1, size: 3, actual_size: 0, ..Default::default() };
    let object = ObjectInfo { size: 9, parts: vec![part], user_defined: HashMap::from([(crypto::META_IV.to_string(), "iv".to_string())]), ..Default::default() };
    let options = ObjectOptions { part_number: 1, ..Default::default() };
    let error = new_get_object_reader(config(), None, object.clone(), &options, &::http::HeaderMap::new()).await.err().expect("the part is refused");
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered), "{error:#}");
    assert!(s3lite_errkit::has(&crate::cmd::part_number_to_range_spec(&object, 1).unwrap_err(), &TamperError::ObjectTampered));
}
