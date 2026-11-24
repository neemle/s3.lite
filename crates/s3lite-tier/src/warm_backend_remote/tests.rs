//! The part size of the uploads to another server of the same family, and the configurations that build such a backend.

use crate::cmd::{
    AppState, MAX_MULTIPART_PUT_OBJECT_SIZE, MAX_PARTS_COUNT, MIN_PART_SIZE,
    new_warm_backend_srv, optimal_part_size,
};
use s3lite_admin_types as admin_types;
#[test]
fn a_small_object_is_uploaded_in_parts_of_the_minimum_size() {
    assert_eq!(optimal_part_size(0).unwrap(), MIN_PART_SIZE);
    assert_eq!(optimal_part_size(1 << 30).unwrap(), MIN_PART_SIZE);
}

#[test]
fn a_large_object_is_cut_so_that_it_fits_the_largest_number_of_parts() {
    // 5 TiB / 10000 parts is 549 MiB: the next multiple of the 128 MiB unit.
    assert_eq!(optimal_part_size(MAX_MULTIPART_PUT_OBJECT_SIZE).unwrap(), 5 * MIN_PART_SIZE);
    let size = 2 * MAX_PARTS_COUNT * MIN_PART_SIZE;
    assert_eq!(optimal_part_size(size).unwrap(), 2 * MIN_PART_SIZE);
}

#[test]
fn an_object_of_unknown_size_is_cut_for_the_largest_object() {
    assert_eq!(optimal_part_size(-1).unwrap(), optimal_part_size(MAX_MULTIPART_PUT_OBJECT_SIZE).unwrap());
}

#[test]
fn an_object_beyond_the_largest_upload_is_refused() {
    let error = optimal_part_size(MAX_MULTIPART_PUT_OBJECT_SIZE + 1).unwrap_err();
    assert_eq!(error.to_string(), "entity too large");
}

fn config() -> admin_types::TierSrv {
    admin_types::TierSrv {
        name: "WARM".to_string(),
        endpoint: "https://remote.example.com:9000".to_string(),
        access_key: "access".to_string(),
        secret_key: "secret".to_string(),
        bucket: "bucket".to_string(),
        prefix: "tier/".to_string(),
        region: "us-east-1".to_string(),
    }
}

fn refusal_of(conf: admin_types::TierSrv) -> String {
    let app = AppState::new();
    new_warm_backend_srv(&app.repl, conf, "WARM").err().expect("refused").to_string()
}

#[test]
fn a_server_tier_needs_both_keys_a_bucket_and_an_endpoint_that_is_a_url() {
    assert!(refusal_of(admin_types::TierSrv { access_key: String::new(), ..config() }).contains("both access and secret keys"));
    assert!(refusal_of(admin_types::TierSrv { secret_key: String::new(), ..config() }).contains("both access and secret keys"));
    assert!(refusal_of(admin_types::TierSrv { bucket: String::new(), ..config() }).contains("no bucket name"));
    assert!(!refusal_of(admin_types::TierSrv { endpoint: "::no url".to_string(), ..config() }).is_empty());
}

#[test]
fn the_backend_keeps_the_bucket_and_the_prefix_without_its_slash() {
    let app = AppState::new();
    let backend = new_warm_backend_srv(&app.repl, config(), "WARM").expect("backend");
    assert_eq!((backend.warm_backend_s3.bucket.as_str(), backend.warm_backend_s3.prefix.as_str()), ("bucket", "tier"));
    assert_eq!(backend.warm_backend_s3.storage_class, "", "the tier of a server has no storage class");
}

#[test]
fn an_endpoint_without_a_port_is_used_as_it_is_and_one_without_a_host_is_refused() {
    let app = AppState::new();
    assert!(new_warm_backend_srv(&app.repl, admin_types::TierSrv { endpoint: "https://remote.example.com".to_string(), ..config() }, "WARM").is_ok());
    assert!(refusal_of(admin_types::TierSrv { endpoint: "mailto:nobody".to_string(), ..config() }).contains("Endpoint url cannot be empty"));
}
