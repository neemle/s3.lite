use super::*;

type Diagnostic = fn(Option<&anyhow::Error>) -> Err;

const STARTUP_DIAGNOSTICS: &[(Diagnostic, &str, &str)] = &[
    (err_invalid_xl_value, "Invalid drive path", "fresh drive"),
    (err_invalid_fso_sync_value, "Invalid O_SYNC value", "passed value"),
    (err_overlapping_domain_value, "Overlapping domain values", "passed value"),
    (err_invalid_domain_value, "Invalid domain value", "passed value"),
    (err_invalid_erasure_set_size, "Invalid erasure set size", "passed value"),
    (err_invalid_credentials, "Invalid credentials", "correct credentials"),
    (err_invalid_root_user_credentials, "Invalid credentials", "correct credentials"),
    (
        err_missing_env_credential_root_user,
        "Missing credential environment variable, \"S3LITE_ROOT_USER\"",
        "S3LITE_ROOT_USER",
    ),
    (
        err_missing_env_credential_root_password,
        "Missing credential environment variable, \"S3LITE_ROOT_PASSWORD\"",
        "S3LITE_ROOT_PASSWORD",
    ),
    (
        err_missing_env_credential_access_key,
        "Missing credential environment variable, \"S3LITE_ACCESS_KEY\"",
        "deprecated",
    ),
    (
        err_missing_env_credential_secret_key,
        "Missing credential environment variable, \"S3LITE_SECRET_KEY\"",
        "deprecated",
    ),
    (err_invalid_erasure_endpoints, "Invalid endpoint(s) in erasure mode", "local/remote paths"),
    (
        err_invalid_number_of_erasure_endpoints,
        "Invalid total number of endpoints for erasure mode",
        "greater or equal to 2",
    ),
    (err_storage_class_value, "Invalid storage class value", "check the value"),
    (err_invalid_address_flag, "--address input is invalid", "--address"),
    (err_invalid_endpoint, "Invalid endpoint for single drive mode", "check the endpoint"),
    (err_unsupported_backend, "Unable to write to the backend", "O_DIRECT"),
    (err_unable_to_write_in_backend, "Unable to write to the backend", "write permissions"),
    (err_tls_read_error, "Cannot read the TLS certificate", "read permissions"),
    (err_tls_unexpected_data, "Invalid TLS certificate", "check your certificate"),
    (err_tls_no_password, "Missing TLS password", "S3LITE_CERT_PASSWD"),
    (
        err_no_certs_and_https_endpoints,
        "HTTPS specified in endpoints, but no TLS certificate is found on the local machine",
        "add TLS certificate",
    ),
    (
        err_certs_and_http_endpoints,
        "HTTP specified in endpoints, but the server in the local machine is configured with a TLS certificate",
        "switch to HTTPS",
    ),
    (err_tls_wrong_password, "Unable to decrypt the private key using the provided password", "S3LITE_CERT_PASSWD"),
    (err_invalid_compression_includes_value, "Invalid compression include value", "passed value"),
    (
        err_invalid_batch_key_rotation_workers_wait,
        "Invalid value for batch key rotation workers wait",
        "non-negative duration",
    ),
    (
        err_invalid_batch_replication_workers_wait,
        "Invalid value for batch replication workers wait",
        "non-negative duration",
    ),
    (
        err_invalid_batch_expiration_workers_wait,
        "Invalid value for batch expiration workers wait",
        "non-negative duration",
    ),
];

#[test]
fn startup_diagnostics_preserve_the_underlying_cause() {
    let cause = anyhow::anyhow!("invalid operator setting");
    for (diagnostic, title, action) in STARTUP_DIAGNOSTICS {
        let message = diagnostic(Some(&cause));
        assert_eq!(message.msg, *title);
        assert!(message.action.contains(action), "{}", message.action);
        assert_eq!(message.to_string(), cause.to_string());
    }

    let workers = err_invalid_replication_workers_value(None);
    assert_eq!(workers.to_string(), "Invalid value for replication workers");
    assert_eq!(workers.hint, "S3LITE_API_REPLICATION_WORKERS: should be > 0");
}

#[test]
fn structured_diagnostics_render_the_cause_and_operator_guidance() {
    let cause = anyhow::anyhow!("partition is read-only");
    let original = new_err_fn("Cannot save configuration", "Check the volume", "Restore write access")(Some(&cause));
    let updated =
        original.msgf(format!("Cannot save {name}", name = "site configuration")).hint("Remount the volume".into());
    assert_eq!(original.msg, "Cannot save configuration");
    assert_eq!(original.hint, "Restore write access");

    let diagnostic = anyhow::Error::new(updated);
    assert_eq!(fmt_error("Startup", Some(&diagnostic), true), "Cannot save site configuration: partition is read-only");
    let pretty = fmt_error("Startup", Some(&diagnostic), false);
    assert!(pretty.contains("Cannot save site configuration"));
    assert!(pretty.contains("Check the volume"));
    assert!(pretty.contains("Remount the volume"));
    assert_eq!(fmt_error("Startup", Some(&cause), true), "partition is read-only");
    assert_eq!(fmt_error("Startup", None, true), "");
    let no_error = fmt_error("Startup", None, false);
    assert!(no_error.contains("Startup: "));
    assert_eq!(no_error.lines().count(), 1);
    assert_eq!(Err::default().to_string(), "<nil>");
}

#[test]
fn listener_errors_explain_address_conflicts_and_permissions() {
    use std::io::{Error, ErrorKind};

    let occupied = anyhow::Error::new(Error::new(ErrorKind::AddrInUse, "already bound"));
    assert_eq!(fmt_error("Listener", Some(&occupied), true), "Specified port is already in use: already bound");

    let denied = anyhow::Error::new(Error::new(ErrorKind::PermissionDenied, "bind denied"));
    let formatted = fmt_error("Listener", Some(&denied), false);
    assert!(formatted.contains("Insufficient permissions to use specified port"));
    assert!(formatted.contains("cap_net_bind_service"));

    let unavailable = anyhow::Error::new(Error::new(ErrorKind::AddrNotAvailable, "address unavailable"));
    assert_eq!(fmt_error("Listener", Some(&unavailable), true), "address unavailable");
}
