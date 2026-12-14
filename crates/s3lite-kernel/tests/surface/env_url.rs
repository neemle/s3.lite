use s3lite_kernel::pkg::envname;
use s3lite_kernel::pkg::env::{get_env_value_from_http};

#[test]
fn malformed_remote_configuration_endpoints_keep_credentials_out_of_errors() {
    let error = get_env_value_from_http(
        "env+tls://reader:example-password@[invalid/config",
        "S3LITE_DNS_WEBHOOK_ENDPOINT",
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "parse environment endpoint: invalid IPv6 address");
}
