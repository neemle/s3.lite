//! The UI errors (`Err*` constructors) and `FmtError`, the text the server prints for a fatal start-up error.
//! The tests run without a terminal on stdout, so the color helpers return the plain text.
use s3lite_config::internal::config::{self, Err};

type Constructor = fn(Option<&anyhow::Error>) -> Err;

/// (constructor, message, action): the text an operator reads, so it is pinned.
fn catalog() -> Vec<(&'static str, Constructor, &'static str, &'static str)> {
    [catalog_start(), catalog_credentials(), catalog_endpoints(), catalog_backend()].concat()
}

fn catalog_start() -> Vec<(&'static str, Constructor, &'static str, &'static str)> {
    vec![
        ("err_invalid_xl_value", config::err_invalid_xl_value, "Invalid drive path", "Please provide a fresh drive for a single-drive s3.lite setup"),
        ("err_overlapping_domain_value", config::err_overlapping_domain_value, "Overlapping domain values", "Please check the passed value"),
        ("err_invalid_domain_value", config::err_invalid_domain_value, "Invalid domain value", "Please check the passed value"),
        ("err_invalid_erasure_set_size", config::err_invalid_erasure_set_size, "Invalid erasure set size", "Please check the passed value"),
        ("err_invalid_root_user_credentials", config::err_invalid_root_user_credentials, "Invalid credentials", "Please provide correct credentials"),
    ]
}

fn catalog_credentials() -> Vec<(&'static str, Constructor, &'static str, &'static str)> {
    vec![
        (
            "err_missing_env_credential_root_user",
            config::err_missing_env_credential_root_user,
            "Missing credential environment variable, \"S3LITE_ROOT_USER\"",
            "Environment variable \"S3LITE_ROOT_USER\" is missing",
        ),
        (
            "err_missing_env_credential_root_password",
            config::err_missing_env_credential_root_password,
            "Missing credential environment variable, \"S3LITE_ROOT_PASSWORD\"",
            "Environment variable \"S3LITE_ROOT_PASSWORD\" is missing",
        ),
        (
            "err_missing_env_credential_access_key",
            config::err_missing_env_credential_access_key,
            "Missing credential environment variable, \"S3LITE_ACCESS_KEY\"",
            "Environment variables \"S3LITE_ACCESS_KEY\" and \"S3LITE_SECRET_KEY\" are deprecated",
        ),
        (
            "err_missing_env_credential_secret_key",
            config::err_missing_env_credential_secret_key,
            "Missing credential environment variable, \"S3LITE_SECRET_KEY\"",
            "Environment variables \"S3LITE_SECRET_KEY\" and \"S3LITE_ACCESS_KEY\" are deprecated",
        ),
    ]
}

fn catalog_endpoints() -> Vec<(&'static str, Constructor, &'static str, &'static str)> {
    vec![
        (
            "err_invalid_erasure_endpoints",
            config::err_invalid_erasure_endpoints,
            "Invalid endpoint(s) in erasure mode",
            "Please provide correct combination of local/remote paths",
        ),
        (
            "err_invalid_number_of_erasure_endpoints",
            config::err_invalid_number_of_erasure_endpoints,
            "Invalid total number of endpoints for erasure mode",
            "Please provide number of endpoints greater or equal to 2",
        ),
    ]
}

fn catalog_backend() -> Vec<(&'static str, Constructor, &'static str, &'static str)> {
    vec![
        ("err_invalid_address_flag", config::err_invalid_address_flag, "--address input is invalid", "Please check --address parameter"),
        ("err_invalid_endpoint", config::err_invalid_endpoint, "Invalid endpoint for single drive mode", "Please check the endpoint"),
        ("err_unsupported_backend", config::err_unsupported_backend, "Unable to write to the backend", "Please ensure your drive supports O_DIRECT"),
        (
            "err_unable_to_write_in_backend",
            config::err_unable_to_write_in_backend,
            "Unable to write to the backend",
            "Please ensure the s3.lite binary has write permissions for the backend",
        ),
        (
            "err_no_certs_and_https_endpoints",
            config::err_no_certs_and_https_endpoints,
            "HTTPS specified in endpoints, but no TLS certificate is found on the local machine",
            "Please add TLS certificate or use HTTP endpoints only",
        ),
        (
            "err_certs_and_http_endpoints",
            config::err_certs_and_http_endpoints,
            "HTTP specified in endpoints, but the server in the local machine is configured with a TLS certificate",
            "Please remove the certificate in the configuration directory or switch to HTTPS",
        ),
    ]
}

#[test]
fn every_ui_error_carries_its_message_and_action_and_wraps_a_cause() {
    let cause = anyhow::anyhow!("the underlying failure");
    for (name, constructor, message, action) in catalog() {
        let bare = constructor(None);
        assert_eq!((bare.msg.as_str(), bare.action.as_str(), bare.detail.as_str()), (message, action, ""), "{name}");
        assert_eq!(bare.error(), message, "{name}: without a cause the message is the text");
        let wrapped = constructor(Some(&cause));
        assert_eq!(wrapped.detail, "the underlying failure", "{name}");
        assert_eq!(wrapped.error(), "the underlying failure", "{name}: the cause wins");
    }
}

#[test]
fn the_root_user_credential_hint_names_the_environment_variables() {
    let hint = config::err_invalid_root_user_credentials(None).hint;
    assert_eq!(hint, "S3LITE_ROOT_USER length should be at least 3, and S3LITE_ROOT_PASSWORD length at least 8 characters");
}

#[test]
fn fmt_error_without_an_error_prints_the_intro_only() {
    assert_eq!(config::fmt_error("Unable to start", None, false), "Unable to start: \n");
    assert_eq!(config::fmt_error("Unable to start", None, true), "");
}

#[test]
fn fmt_error_prints_a_plain_error_as_message() {
    let error = anyhow::anyhow!("disk is full");
    assert_eq!(config::fmt_error("Unable to start", Some(&error), false), "Unable to start: disk is full\n");
    assert_eq!(config::fmt_error("Unable to start", Some(&error), true), "disk is full");
}

#[test]
fn fmt_error_prints_the_action_and_the_hint_of_a_ui_error() {
    let error: anyhow::Error = config::err_invalid_domain_value(None).into();
    let text = config::fmt_error("Unable to start", Some(&error), false);
    assert_eq!(
        text,
        "Unable to start: Invalid domain value\n> Please check the passed value\nHINT:\n  Domain can only accept DNS compatible values"
    );
    // an error with an action and no hint stops after the action
    let error: anyhow::Error = config::err_unsupported_backend(None).into();
    assert_eq!(config::fmt_error("Unable to start", Some(&error), false), "Unable to start: Unable to write to the backend\n> Please ensure your drive supports O_DIRECT\n");
}

#[test]
fn fmt_error_json_adds_the_detail_of_a_ui_error() {
    let cause = anyhow::anyhow!("bad suffix");
    let error: anyhow::Error = config::err_invalid_domain_value(Some(&cause)).into();
    assert_eq!(config::fmt_error("ignored", Some(&error), true), "Invalid domain value: bad suffix");
    let error: anyhow::Error = config::err_invalid_domain_value(None).into();
    assert_eq!(config::fmt_error("ignored", Some(&error), true), "Invalid domain value");
}

#[test]
fn fmt_error_maps_a_busy_port_and_a_privileged_port_to_ui_errors() {
    let busy: anyhow::Error = std::io::Error::new(std::io::ErrorKind::AddrInUse, "address in use").into();
    assert_eq!(
        config::fmt_error("Unable to start", Some(&busy), false),
        "Unable to start: Specified port is already in use\n> Please ensure no other program uses the same address/port\n"
    );
    assert_eq!(config::fmt_error("x", Some(&busy), true), "Specified port is already in use: address in use");
    let denied: anyhow::Error = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied").into();
    let text = config::fmt_error("Unable to start", Some(&denied), false);
    assert!(text.starts_with("Unable to start: Insufficient permissions to use specified port\n> Please ensure the s3.lite binary has 'cap_net_bind_service=+ep' permissions\nHINT:\n  Use 'sudo setcap"), "{text}");
    // any other io error is an ordinary message
    let other: anyhow::Error = std::io::Error::new(std::io::ErrorKind::NotFound, "gone").into();
    assert_eq!(config::fmt_error("Unable to start", Some(&other), false), "Unable to start: gone\n");
}
