//! `is_present` decides which KMS the environment configures: a complete KES configuration, a complete static key,
//! or nothing at all. An incomplete or a doubled configuration is refused before any KMS is contacted, and so is
//! every variable of the s3.lite KMS, for which this build has no client. `expand_endpoints` turns the endpoint
//! setting into the list of servers a KES client dials. No server stands here.
use super::*;
use crate::internal::kms::config::constants::{ENV_KMSAPI_KEY, ENV_KMS_DEFAULT_KEY, ENV_KMS_ENCLAVE, ENV_KMS_ENDPOINT};
use crate::internal::kms::config::key_kes::key_kes_tests::{KmsEnv, TempPath, api_key_text, static_key_text};

/// A KES endpoint that is never dialed: these tests only read the environment.
const KES_ENDPOINT: &str = "http://kes.example:9603";

#[test]
fn an_environment_without_a_kms_variable_is_no_configuration() {
    let _env = KmsEnv::new();
    assert!(!is_present().expect("no KMS variable is set"), "without a KMS variable there is no KMS");
}

#[test]
fn a_variable_of_the_s3_lite_kms_is_refused() {
    let _env = KmsEnv::new();
    for var in [ENV_KMS_ENDPOINT, ENV_KMS_ENCLAVE, ENV_KMS_DEFAULT_KEY, ENV_KMSAPI_KEY] {
        _env.set(var, "anything");
        let error = is_present().expect_err("a variable of the s3.lite KMS is set");
        assert_eq!(error.to_string(), format!("kms: '{var}' configures the s3.lite KMS, which this build does not support: use KES or a static key"), "the refused variable is named");
        _env.clear(var);
    }
}

#[test]
fn a_complete_kes_configuration_is_present() {
    let _env = KmsEnv::new();
    _env.kes_with_api_key(KES_ENDPOINT);
    assert!(is_present().expect("an endpoint, a key name and an API key"), "an endpoint, a default key and an API key are a KMS");
}

#[test]
fn a_kes_configuration_is_incomplete_until_every_required_variable_is_there() {
    let _env = KmsEnv::new();
    _env.kes_with_api_key(KES_ENDPOINT);

    _env.clear(ENV_KES_ENDPOINT);
    let error = is_present().expect_err("the endpoint is missing");
    assert_eq!(error.to_string(), "kms: incomplete KES configuration: missing 'S3LITE_KMS_KES_ENDPOINT'");

    _env.set(ENV_KES_ENDPOINT, KES_ENDPOINT);
    _env.clear(ENV_KES_DEFAULT_KEY);
    let error = is_present().expect_err("the default key is missing");
    assert_eq!(error.to_string(), "kms: incomplete KES configuration: missing 'S3LITE_KMS_KES_KEY_NAME'");

    _env.set(ENV_KES_DEFAULT_KEY, "mykey");
    _env.clear(ENV_KESAPI_KEY);
    let error = is_present().expect_err("neither an API key nor a client certificate");
    assert_eq!(error.to_string(), "kms: incomplete KES configuration: missing authentication method");
}

#[test]
fn a_client_certificate_needs_both_of_its_files() {
    let _env = KmsEnv::new();
    _env.set(ENV_KES_ENDPOINT, KES_ENDPOINT);
    _env.set(ENV_KES_DEFAULT_KEY, "mykey");

    _env.set(ENV_KES_CLIENT_CERT, "/s3lite-crypto-test/kes.crt");
    let error = is_present().expect_err("the certificate without its key");
    assert_eq!(error.to_string(), "kms: incomplete KES configuration: missing 'S3LITE_KMS_KES_KEY_FILE'");

    _env.clear(ENV_KES_CLIENT_CERT);
    _env.set(ENV_KES_CLIENT_KEY, "/s3lite-crypto-test/kes.key");
    let error = is_present().expect_err("the key without its certificate");
    assert_eq!(error.to_string(), "kms: incomplete KES configuration: missing 'S3LITE_KMS_KES_CERT_FILE'");

    _env.set(ENV_KES_CLIENT_CERT, "/s3lite-crypto-test/kes.crt");
    assert!(is_present().expect("a certificate and its key"), "mTLS is a complete authentication method");

    _env.set(ENV_KESAPI_KEY, &api_key_text(&[3u8; 32]));
    let error = is_present().expect_err("an API key and a client certificate at the same time");
    assert_eq!(error.to_string(), "kms: invalid KES configuration: 'S3LITE_KMS_KES_API_KEY' and client certificate are both present");
}

#[test]
fn a_static_key_alone_is_a_configuration() {
    let _env = KmsEnv::new();
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));
    assert!(is_present().expect("the static key of the environment"), "a static key is the built-in KMS");
}

#[test]
fn a_static_key_given_both_as_a_key_and_as_a_file_is_refused() {
    let _env = KmsEnv::new();
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));
    let file = TempPath::file("static-key-file", static_key_text("otherkey", &[8u8; 32]).as_bytes());
    _env.set(ENV_KMS_SECRET_KEY_FILE, &file.text());

    let error = is_present().expect_err("the key and the key file at the same time");
    assert_eq!(error.to_string(), "kms: invalid configuration for static KMS key: 'S3LITE_KMS_SECRET_KEY' and 'S3LITE_KMS_SECRET_KEY_FILE' are present");
}

#[test]
fn two_kms_configurations_at_once_are_refused() {
    let _env = KmsEnv::new();
    _env.kes_with_api_key(KES_ENDPOINT);
    _env.static_key(&static_key_text("mykey", &[7u8; 32]));

    let error = is_present().expect_err("KES and a static key at the same time");
    assert_eq!(error.to_string(), "kms: both KES and static-key configuration are present");
}

#[test]
fn the_implicit_static_key_of_the_container_image_is_not_a_configuration() {
    let _env = KmsEnv::new();

    // The image always sets the file variable; a path that is not there is not an explicit configuration.
    _env.set(ENV_KMS_SECRET_KEY_FILE, "/s3lite-crypto-absent/srv_master_key");
    assert!(!is_present().expect("the file of the image is not there"), "a key file that is missing is dropped instead of being an error");

    _env.set(ENV_KMS_SECRET_KEY_FILE, "");
    assert!(!is_present().expect("the file variable is empty"), "an empty key file is no configuration");

    _env.set(ENV_KMS_SECRET_KEY, "");
    assert!(!is_present().expect("the key variable is empty"), "an empty key is no configuration");
}

#[test]
fn the_endpoints_of_the_setting_are_split_on_the_comma() {
    assert_eq!(expand_endpoints("").expect("an empty setting"), Vec::<String>::new(), "an empty setting names no endpoint");
    assert_eq!(expand_endpoints(KES_ENDPOINT).expect("one endpoint"), vec![KES_ENDPOINT.to_string()], "a single endpoint is kept as it is written");
    assert_eq!(expand_endpoints(" http://kes-a.example:9603 , , http://kes-b.example:9603 ").expect("two endpoints"), vec!["http://kes-a.example:9603".to_string(), "http://kes-b.example:9603".to_string()], "the parts are trimmed and an empty part is skipped");
}

#[test]
fn an_endpoint_range_becomes_one_endpoint_per_value() {
    assert_eq!(expand_endpoints("http://kes{1...3}.example:9603").expect("a range of endpoints"), vec![
        "http://kes1.example:9603".to_string(),
        "http://kes2.example:9603".to_string(),
        "http://kes3.example:9603".to_string(),
    ], "the range is expanded in place into one endpoint per value");
}

#[test]
fn an_endpoint_range_that_does_not_parse_is_refused() {
    let error = expand_endpoints("http://kes{5...1}.example:9603").expect_err("an inverted range");
    assert_eq!(error.to_string(), "kms: invalid endpoint 'http://kes{5...1}.example:9603': incorrect range start 5 cannot be bigger than end 1");

    let error = expand_endpoints("http://kes{1...}.example:9603").expect_err("a range without an end");
    assert_eq!(error.to_string(), "kms: invalid endpoint 'http://kes{1...}.example:9603': strconv.ParseUint: parsing \"\": invalid syntax");
}