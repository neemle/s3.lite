//! PORT OF go-src/internal/config/errors.go (248 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::config::constants::{ENV_ACCESS_KEY, ENV_ROOT_PASSWORD, ENV_ROOT_USER, ENV_SECRET_KEY};
use crate::internal::config::errors_utils::{Err, new_err_fn};
use base64::Engine as _;
use rustls::pki_types::pem::PemObject as _;

// UI errors
// Go: `ErrXxx = newErrFn(msg, action, hint)` package vars of type ErrFn, called as `ErrXxx(err)`.
// Rust: each var is a fn with the same name taking `Option<&anyhow::Error>` so call sites keep working.

pub fn err_invalid_xl_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid drive path",
        "Please provide a fresh drive for a single-drive s3.lite setup",
        "s3.lite only supports fresh drive paths",
    )(err)
}

pub fn err_invalid_fso_sync_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid O_SYNC value",
        "Please check the passed value",
        "Can only accept `on` and `off` values. To enable O_SYNC for fs backend, set this value to `on`",
    )(err)
}

pub fn err_overlapping_domain_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Overlapping domain values",
        "Please check the passed value",
        "S3LITE_DOMAIN only accepts non-overlapping domain values",
    )(err)
}

pub fn err_invalid_domain_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid domain value",
        "Please check the passed value",
        "Domain can only accept DNS compatible values",
    )(err)
}

pub fn err_invalid_erasure_set_size(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid erasure set size",
        "Please check the passed value",
        "Erasure set can only accept any of [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16] values",
    )(err)
}

pub fn err_invalid_credentials(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid credentials",
        "Please provide correct credentials",
        r#"Access key length should be at least 3, and secret key length at least 8 characters"#,
    )(err)
}

pub fn err_invalid_root_user_credentials(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid credentials",
        "Please provide correct credentials",
        &format!("{} length should be at least 3, and {} length at least 8 characters", ENV_ROOT_USER, ENV_ROOT_PASSWORD),
    )(err)
}

pub fn err_missing_env_credential_root_user(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        &format!("Missing credential environment variable, \"{}\"", ENV_ROOT_USER),
        &format!("Environment variable \"{}\" is missing", ENV_ROOT_USER),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn err_missing_env_credential_root_password(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        &format!("Missing credential environment variable, \"{}\"", ENV_ROOT_PASSWORD),
        &format!("Environment variable \"{}\" is missing", ENV_ROOT_PASSWORD),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn err_missing_env_credential_access_key(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        &format!("Missing credential environment variable, \"{}\"", ENV_ACCESS_KEY),
        &format!("Environment variables \"{}\" and \"{}\" are deprecated", ENV_ACCESS_KEY, ENV_SECRET_KEY),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn err_missing_env_credential_secret_key(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        &format!("Missing credential environment variable, \"{}\"", ENV_SECRET_KEY),
        &format!("Environment variables \"{}\" and \"{}\" are deprecated", ENV_SECRET_KEY, ENV_ACCESS_KEY),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn err_invalid_erasure_endpoints(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid endpoint(s) in erasure mode",
        "Please provide correct combination of local/remote paths",
        "For more information, please refer to https://s3.lite/docs/operations/concepts/erasure-coding/",
    )(err)
}

pub fn err_invalid_number_of_erasure_endpoints(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid total number of endpoints for erasure mode",
        "Please provide number of endpoints greater or equal to 2",
        "For more information, please refer to https://s3.lite/docs/operations/concepts/erasure-coding/",
    )(err)
}

pub(crate) fn err_storage_class_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid storage class value",
        "Please check the value",
        r#"S3LITE_STORAGE_CLASS_STANDARD: Format "EC:<Default_Parity_Standard_Class>" (e.g. "EC:3"). This sets the number of parity drives for s3.lite in Standard mode. Objects are stored in Standard mode if no storage class is defined in the Put request.
S3LITE_STORAGE_CLASS_RRS: Format "EC:<Default_Parity_Reduced_Redundancy_Class>" (e.g. "EC:3"). This sets the number of parity drives for s3.lite in Reduced Redundancy mode. Objects are stored in Reduced Redundancy mode if the Put request specifies the RRS storage class.
See https://s3.lite/docs/operations/concepts/erasure-coding/ for more information."#,
    )(err)
}

pub fn err_invalid_address_flag(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "--address input is invalid",
        "Please check --address parameter",
        "--address binds to a specific ADDRESS:PORT, ADDRESS can be an IPv4/IPv6 address or hostname (default port is ':9000')\n\tExamples: --address ':443'\n\t\t  --address '172.16.34.31:9000'\n\t\t  --address '[fe80::da00:a6c8:e3ae:ddd7]:9000'",
    )(err)
}

pub fn err_invalid_endpoint(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid endpoint for single drive mode",
        "Please check the endpoint",
        "Single-Node modes requires absolute path without hostnames:\nExamples:\n   $ s3lite server /data/s3.lite/ # Single Node Single Drive\n   $ s3lite server /data-{1...4}/s3.lite # Single Node Multi Drive",
    )(err)
}

pub fn err_unsupported_backend(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Unable to write to the backend",
        "Please ensure your drive supports O_DIRECT",
        "",
    )(err)
}

pub fn err_unable_to_write_in_backend(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Unable to write to the backend",
        "Please ensure the s3.lite binary has write permissions for the backend",
        r#"Verify that the s3.lite binary is running as the same user who has write permissions for the backend"#,
    )(err)
}

pub(crate) fn err_port_already_in_use(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Port is already in use",
        "Please ensure no other program uses the same address/port",
        "",
    )(err)
}

pub(crate) fn err_port_access(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Unable to use specified port",
        "Please ensure the s3.lite binary has 'cap_net_bind_service=+ep' permissions",
        r#"Use 'sudo setcap cap_net_bind_service=+ep /path/to/s3.lite' to provide sufficient permissions"#,
    )(err)
}

pub(crate) fn err_tls_read_error(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Cannot read the TLS certificate",
        "Please check if the certificate has the proper owner and read permissions",
        "",
    )(err)
}

pub(crate) fn err_tls_unexpected_data(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid TLS certificate",
        "Please check your certificate",
        "",
    )(err)
}

pub(crate) fn err_tls_no_password(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Missing TLS password",
        "Please set the password to environment variable `S3LITE_CERT_PASSWD` so that the private key can be decrypted",
        "",
    )(err)
}

pub fn err_no_certs_and_https_endpoints(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "HTTPS specified in endpoints, but no TLS certificate is found on the local machine",
        "Please add TLS certificate or use HTTP endpoints only",
        "Refer to https://s3.lite/docs/operations/network-encryption/ for information about how to load a TLS certificate in your server",
    )(err)
}

pub fn err_certs_and_http_endpoints(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "HTTP specified in endpoints, but the server in the local machine is configured with a TLS certificate",
        "Please remove the certificate in the configuration directory or switch to HTTPS",
        "",
    )(err)
}

pub(crate) fn err_tls_wrong_password(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Unable to decrypt the private key using the provided password",
        "Please set the correct password in environment variable `S3LITE_CERT_PASSWD`",
        "",
    )(err)
}

pub(crate) fn err_invalid_compression_includes_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid compression include value",
        "Please check the passed value",
        "Compress extensions/mime-types are delimited by `,`. For eg, S3LITE_COMPRESS_MIME_TYPES=\"A,B,C\"",
    )(err)
}

pub(crate) fn err_invalid_replication_workers_value(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid value for replication workers",
        "",
        "S3LITE_API_REPLICATION_WORKERS: should be > 0",
    )(err)
}

pub(crate) fn err_invalid_batch_key_rotation_workers_wait(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid value for batch key rotation workers wait",
        "Please input a non-negative duration",
        "keyrotation_workers_wait should be > 0ms",
    )(err)
}

pub(crate) fn err_invalid_batch_replication_workers_wait(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid value for batch replication workers wait",
        "Please input a non-negative duration",
        "replication_workers_wait should be > 0ms",
    )(err)
}

pub(crate) fn err_invalid_batch_expiration_workers_wait(err: Option<&anyhow::Error>) -> Err {
    new_err_fn(
        "Invalid value for batch expiration workers wait",
        "Please input a non-negative duration",
        "expiration_workers_wait should be > 0ms",
    )(err)
}
