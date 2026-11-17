//! PORT OF go-src/internal/config/errors.go (248 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// UI errors
// Go: `ErrXxx = newErrFn(msg, action, hint)` package vars of type ErrFn, called as `ErrXxx(err)`.
// Rust: each var is a fn with the same name taking `Option<&anyhow::Error>` so call sites keep working.

pub fn ErrInvalidXLValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid drive path",
        "Please provide a fresh drive for a single-drive s3.lite setup",
        "s3.lite only supports fresh drive paths",
    )(err)
}

pub fn ErrInvalidBrowserValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid console value",
        "Please check the passed value",
        "Environment can only accept `on` and `off` values. To disable Console access, set this value to `off`",
    )(err)
}

pub fn ErrInvalidFSOSyncValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid O_SYNC value",
        "Please check the passed value",
        "Can only accept `on` and `off` values. To enable O_SYNC for fs backend, set this value to `on`",
    )(err)
}

pub fn ErrOverlappingDomainValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Overlapping domain values",
        "Please check the passed value",
        "S3LITE_DOMAIN only accepts non-overlapping domain values",
    )(err)
}

pub fn ErrInvalidDomainValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid domain value",
        "Please check the passed value",
        "Domain can only accept DNS compatible values",
    )(err)
}

pub fn ErrInvalidErasureSetSize(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid erasure set size",
        "Please check the passed value",
        "Erasure set can only accept any of [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16] values",
    )(err)
}

pub fn ErrInvalidWormValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid WORM value",
        "Please check the passed value",
        "WORM can only accept `on` and `off` values. To enable WORM, set this value to `on`",
    )(err)
}

pub fn ErrInvalidConfigDecryptionKey(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Incorrect encryption key to decrypt internal data",
        "Please set the correct default KMS key value or the correct root credentials for older s3.lite versions.",
        r#"Revert S3LITE_KMS_KES_KEY_NAME or S3LITE_ROOT_USER/S3LITE_ROOT_PASSWORD (for older s3.lite versions) to be able to decrypt the internal data again."#,
    )(err)
}

pub fn ErrInvalidCredentials(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid credentials",
        "Please provide correct credentials",
        r#"Access key length should be at least 3, and secret key length at least 8 characters"#,
    )(err)
}

pub fn ErrInvalidRootUserCredentials(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid credentials",
        "Please provide correct credentials",
        &format!("{} length should be at least 3, and {} length at least 8 characters", EnvRootUser, EnvRootPassword),
    )(err)
}

pub fn ErrMissingEnvCredentialRootUser(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        &format!("Missing credential environment variable, \"{}\"", EnvRootUser),
        &format!("Environment variable \"{}\" is missing", EnvRootUser),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn ErrMissingEnvCredentialRootPassword(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        &format!("Missing credential environment variable, \"{}\"", EnvRootPassword),
        &format!("Environment variable \"{}\" is missing", EnvRootPassword),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn ErrMissingEnvCredentialAccessKey(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        &format!("Missing credential environment variable, \"{}\"", EnvAccessKey),
        &format!("Environment variables \"{}\" and \"{}\" are deprecated", EnvAccessKey, EnvSecretKey),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn ErrMissingEnvCredentialSecretKey(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        &format!("Missing credential environment variable, \"{}\"", EnvSecretKey),
        &format!("Environment variables \"{}\" and \"{}\" are deprecated", EnvSecretKey, EnvAccessKey),
        r#"Root user name (access key) and root password (secret key) are expected to be specified via environment variables S3LITE_ROOT_USER and S3LITE_ROOT_PASSWORD respectively"#,
    )(err)
}

pub fn ErrInvalidErasureEndpoints(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid endpoint(s) in erasure mode",
        "Please provide correct combination of local/remote paths",
        "For more information, please refer to https://s3.lite/docs/operations/concepts/erasure-coding/",
    )(err)
}

pub fn ErrInvalidNumberOfErasureEndpoints(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid total number of endpoints for erasure mode",
        "Please provide number of endpoints greater or equal to 2",
        "For more information, please refer to https://s3.lite/docs/operations/concepts/erasure-coding/",
    )(err)
}

pub fn ErrStorageClassValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid storage class value",
        "Please check the value",
        r#"S3LITE_STORAGE_CLASS_STANDARD: Format "EC:<Default_Parity_Standard_Class>" (e.g. "EC:3"). This sets the number of parity drives for s3.lite in Standard mode. Objects are stored in Standard mode if no storage class is defined in the Put request.
S3LITE_STORAGE_CLASS_RRS: Format "EC:<Default_Parity_Reduced_Redundancy_Class>" (e.g. "EC:3"). This sets the number of parity drives for s3.lite in Reduced Redundancy mode. Objects are stored in Reduced Redundancy mode if the Put request specifies the RRS storage class.
See https://s3.lite/docs/operations/concepts/erasure-coding/ for more information."#,
    )(err)
}

pub fn ErrUnexpectedBackendVersion(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Backend version seems to be too recent",
        "Please update to the latest s3.lite version",
        "",
    )(err)
}

pub fn ErrInvalidAddressFlag(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "--address input is invalid",
        "Please check --address parameter",
        "--address binds to a specific ADDRESS:PORT, ADDRESS can be an IPv4/IPv6 address or hostname (default port is ':9000')\n\tExamples: --address ':443'\n\t\t  --address '172.16.34.31:9000'\n\t\t  --address '[fe80::da00:a6c8:e3ae:ddd7]:9000'",
    )(err)
}

pub fn ErrInvalidEndpoint(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid endpoint for single drive mode",
        "Please check the endpoint",
        "Single-Node modes requires absolute path without hostnames:\nExamples:\n   $ s3lite server /data/s3.lite/ # Single Node Single Drive\n   $ s3lite server /data-{1...4}/s3.lite # Single Node Multi Drive",
    )(err)
}

pub fn ErrUnsupportedBackend(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Unable to write to the backend",
        "Please ensure your drive supports O_DIRECT",
        "",
    )(err)
}

pub fn ErrUnableToWriteInBackend(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Unable to write to the backend",
        "Please ensure the s3.lite binary has write permissions for the backend",
        r#"Verify that the s3.lite binary is running as the same user who has write permissions for the backend"#,
    )(err)
}

pub fn ErrPortAlreadyInUse(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Port is already in use",
        "Please ensure no other program uses the same address/port",
        "",
    )(err)
}

pub fn ErrPortAccess(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Unable to use specified port",
        "Please ensure the s3.lite binary has 'cap_net_bind_service=+ep' permissions",
        r#"Use 'sudo setcap cap_net_bind_service=+ep /path/to/s3.lite' to provide sufficient permissions"#,
    )(err)
}

pub fn ErrTLSReadError(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Cannot read the TLS certificate",
        "Please check if the certificate has the proper owner and read permissions",
        "",
    )(err)
}

pub fn ErrTLSUnexpectedData(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid TLS certificate",
        "Please check your certificate",
        "",
    )(err)
}

pub fn ErrTLSNoPassword(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Missing TLS password",
        "Please set the password to environment variable `S3LITE_CERT_PASSWD` so that the private key can be decrypted",
        "",
    )(err)
}

pub fn ErrNoCertsAndHTTPSEndpoints(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "HTTPS specified in endpoints, but no TLS certificate is found on the local machine",
        "Please add TLS certificate or use HTTP endpoints only",
        "Refer to https://s3.lite/docs/operations/network-encryption/ for information about how to load a TLS certificate in your server",
    )(err)
}

pub fn ErrCertsAndHTTPEndpoints(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "HTTP specified in endpoints, but the server in the local machine is configured with a TLS certificate",
        "Please remove the certificate in the configuration directory or switch to HTTPS",
        "",
    )(err)
}

pub fn ErrTLSWrongPassword(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Unable to decrypt the private key using the provided password",
        "Please set the correct password in environment variable `S3LITE_CERT_PASSWD`",
        "",
    )(err)
}

pub fn ErrUnexpectedError(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Unexpected error",
        "Please report this s3.lite error at the s3.lite issue tracker",
        "",
    )(err)
}

pub fn ErrInvalidCompressionIncludesValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid compression include value",
        "Please check the passed value",
        "Compress extensions/mime-types are delimited by `,`. For eg, S3LITE_COMPRESS_MIME_TYPES=\"A,B,C\"",
    )(err)
}

pub fn ErrInvalidReplicationWorkersValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid value for replication workers",
        "",
        "S3LITE_API_REPLICATION_WORKERS: should be > 0",
    )(err)
}

pub fn ErrInvalidTransitionWorkersValue(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid value for transition workers",
        "",
        "S3LITE_API_TRANSITION_WORKERS: should be >= GOMAXPROCS/2",
    )(err)
}

pub fn ErrInvalidBatchKeyRotationWorkersWait(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid value for batch key rotation workers wait",
        "Please input a non-negative duration",
        "keyrotation_workers_wait should be > 0ms",
    )(err)
}

pub fn ErrInvalidBatchReplicationWorkersWait(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid value for batch replication workers wait",
        "Please input a non-negative duration",
        "replication_workers_wait should be > 0ms",
    )(err)
}

pub fn ErrInvalidBatchExpirationWorkersWait(err: Option<&anyhow::Error>) -> Err {
    newErrFn(
        "Invalid value for batch expiration workers wait",
        "Please input a non-negative duration",
        "expiration_workers_wait should be > 0ms",
    )(err)
}
