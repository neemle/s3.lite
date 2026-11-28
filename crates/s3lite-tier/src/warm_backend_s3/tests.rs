//! The configurations that build an S3 warm backend, and the destination of an object on the remote.

use crate::cmd::{AppState, new_warm_backend_s3, s3_tier_credentials, validate_s3_tier_credentials};
use s3lite_admin_types as admin_types;
fn config() -> admin_types::TierS3 {
    admin_types::TierS3 {
        name: "COLD".to_string(),
        endpoint: "https://s3.example.com:9000".to_string(),
        access_key: "access".to_string(),
        secret_key: "secret".to_string(),
        bucket: "bucket".to_string(),
        prefix: "tier/".to_string(),
        region: "us-east-1".to_string(),
        storage_class: "STANDARD_IA".to_string(),
        ..Default::default()
    }
}

fn refusal_of(conf: admin_types::TierS3) -> String {
    let app = AppState::new();
    new_warm_backend_s3(&app.repl, conf, "COLD").err().expect("refused").to_string()
}

#[test]
fn the_backend_keeps_the_bucket_the_prefix_without_its_slash_and_the_storage_class() {
    let app = AppState::new();
    let backend = new_warm_backend_s3(&app.repl, config(), "COLD").expect("backend");
    assert_eq!((backend.bucket.as_str(), backend.prefix.as_str(), backend.storage_class.as_str()), ("bucket", "tier", "STANDARD_IA"));
    assert_eq!(backend.get_dest("a/b"), "tier/a/b");
}

#[test]
fn without_a_prefix_the_object_is_at_the_root_of_the_bucket() {
    let app = AppState::new();
    let backend = new_warm_backend_s3(&app.repl, admin_types::TierS3 { prefix: String::new(), ..config() }, "COLD").expect("backend");
    assert_eq!(backend.get_dest("a/b"), "a/b");
}

#[test]
fn credentials_that_contradict_each_other_are_refused() {
    let token = |file: &str, arn: &str| admin_types::TierS3 { aws_role_web_identity_token_file: file.to_string(), aws_role_arn: arn.to_string(), ..config() };
    assert!(refusal_of(token("/token", "")).contains("token file and the role ARN"));
    assert!(refusal_of(token("", "arn:aws:iam::1:role/tier")).contains("token file and the role ARN"));
    assert!(refusal_of(admin_types::TierS3 { secret_key: String::new(), ..config() }).contains("access and secret keys"));
    assert!(refusal_of(admin_types::TierS3 { aws_role: true, ..config() }).contains("AWS Role cannot be activated"));
    assert!(refusal_of(admin_types::TierS3 { bucket: String::new(), ..config() }).contains("no bucket name"));
}

#[test]
fn a_tier_without_any_credentials_is_refused() {
    let none = admin_types::TierS3 { access_key: String::new(), secret_key: String::new(), ..config() };
    assert!(refusal_of(none).contains("insufficient parameters"));
}

#[test]
fn an_endpoint_that_is_no_url_is_refused() {
    assert!(!refusal_of(admin_types::TierS3 { endpoint: "::no url".to_string(), ..config() }).is_empty());
}

#[test]
fn the_role_of_the_host_and_the_web_identity_of_a_token_file_are_credentials_too() {
    let app = AppState::new();
    let role = admin_types::TierS3 { aws_role: true, access_key: String::new(), secret_key: String::new(), ..config() };
    assert!(new_warm_backend_s3(&app.repl, role, "COLD").is_ok());
    let identity = |session: &str| admin_types::TierS3 {
        access_key: String::new(),
        secret_key: String::new(),
        aws_role_web_identity_token_file: "/var/run/token".to_string(),
        aws_role_arn: "arn:aws:iam::1:role/tier".to_string(),
        aws_role_session_name: session.to_string(),
        ..config()
    };
    assert!(new_warm_backend_s3(&app.repl, identity("named-session"), "COLD").is_ok());
    assert!(new_warm_backend_s3(&app.repl, identity(""), "COLD").is_ok(), "a session name is made up when none is given");
}

#[test]
fn a_role_of_the_host_refuses_a_token_file_or_keys_next_to_it() {
    let role = admin_types::TierS3 { aws_role: true, access_key: String::new(), secret_key: String::new(), ..config() };
    assert!(validate_s3_tier_credentials(&role).is_ok());
    let with_keys = admin_types::TierS3 { access_key: "access".to_string(), secret_key: "secret".to_string(), ..role.clone() };
    assert!(validate_s3_tier_credentials(&with_keys).unwrap_err().to_string().contains("AWS Role cannot be activated"));
    let with_token = admin_types::TierS3 { aws_role_web_identity_token_file: "/token".to_string(), aws_role_arn: "arn".to_string(), ..role };
    assert!(validate_s3_tier_credentials(&with_token).unwrap_err().to_string().contains("AWS Role cannot be activated"));
}

#[test]
fn half_of_a_pair_of_credentials_is_no_credential() {
    let token_only = admin_types::TierS3 { access_key: String::new(), secret_key: String::new(), aws_role_web_identity_token_file: "/token".to_string(), ..config() };
    assert!(s3_tier_credentials(&token_only).err().expect("refused").to_string().contains("insufficient parameters"));
    let access_only = admin_types::TierS3 { secret_key: String::new(), ..config() };
    assert!(s3_tier_credentials(&access_only).err().expect("refused").to_string().contains("insufficient parameters"));
}

#[test]
fn role_and_named_web_identity_configurations_create_providers_without_retrieving_credentials() {
    let no_static_keys = admin_types::TierS3 {
        access_key: String::new(),
        secret_key: String::new(),
        ..config()
    };
    let instance_role = admin_types::TierS3 {
        aws_role: true,
        ..no_static_keys.clone()
    };
    let named_web_identity = admin_types::TierS3 {
        aws_role_web_identity_token_file: "projected-identity-token".into(),
        aws_role_arn: "arn:aws:iam::123456789012:role/archive-tier".into(),
        aws_role_session_name: "archive-refresh".into(),
        ..no_static_keys
    };
    for configuration in [instance_role, named_web_identity] {
        validate_s3_tier_credentials(&configuration).unwrap();
        assert!(s3_tier_credentials(&configuration).is_ok());
    }
}

#[test]
fn an_endpoint_without_a_port_is_used_as_it_is_and_one_without_a_host_is_refused() {
    let app = AppState::new();
    assert!(new_warm_backend_s3(&app.repl, admin_types::TierS3 { endpoint: "https://s3.example.com".to_string(), ..config() }, "COLD").is_ok());
    assert!(refusal_of(admin_types::TierS3 { endpoint: "mailto:nobody".to_string(), ..config() }).contains("Endpoint url cannot be empty"));
}
