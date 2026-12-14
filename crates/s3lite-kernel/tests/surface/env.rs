use anyhow::anyhow;
use s3lite_kernel::pkg::envname;
use s3lite_kernel::pkg::env::{get_value, list_all, lock_set_env, lookup_env};

#[test]
fn listing_configuration_reports_each_aliased_name_once() {
    const PRIMARY: &str = "S3LITE_KERNEL_TEST_ENDPOINTS_PRIMARY";
    const ALIAS: &str = "SILO_KERNEL_TEST_ENDPOINTS_PRIMARY";
    struct DropOverrides;
    impl Drop for DropOverrides {
        fn drop(&mut self) {
            envname::drop_override(PRIMARY);
            envname::drop_override(ALIAS);
        }
    }
    let _overrides = DropOverrides;
    envname::override_var(PRIMARY, Some("east"));
    envname::override_var(ALIAS, Some("west"));
    assert_eq!(list_all("SILO_KERNEL_TEST_ENDPOINTS_PRIMARY"), [PRIMARY]);
}

#[test]
fn a_malformed_remote_value_falls_back_to_the_declared_default() {
    const KEY: &str = "S3LITE_KERNEL_TEST_REMOTE_FALLBACK";
    struct DropOverride;
    impl Drop for DropOverride {
        fn drop(&mut self) {
            envname::drop_override(KEY);
        }
    }

    let _lock = lock_set_env();
    let _override = DropOverride;
    envname::override_var(KEY, Some("env://[::1"));
    assert!(lookup_env(KEY).unwrap_err().to_string().starts_with("parse"));
    assert_eq!(get_value(KEY, "fallback"), "fallback");
}

/// The test authority of the config crate (a public fixture), in DER as base64.
const TEST_AUTHORITY: &str = "MIIBmDCCAT+gAwIBAgIUSLHKEBt2CQK1tQ9EL90n6s8DN3AwCgYIKoZIzj0EAwIwGTEXMBUGA1UEAwwOczNsaXRlIHRlc3QgY2EwIBcNMjYxMTE0MjIzOTA5WhgPMjEyNjEwMjEyMjM5MDlaMBkxFzAVBgNVBAMMDnMzbGl0ZSB0ZXN0IGNhMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE0pnc3xdokEk8vwmRF8TN5E41V8xQugp3lwk8DIYTU6xxZqDe+IYSB/fDpI3XDTODb3/ssYyAgNlMulI3fgtgy6NjMGEwHQYDVR0OBBYEFDu/m6kuqxxoZLXr295qLYziPg9ZMB8GA1UdIwQYMBaAFDu/m6kuqxxoZLXr295qLYziPg9ZMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgIEMAoGCCqGSM49BAMCA0cAMEQCICtbLnIQ/eVdD1TfA6PRk5Z8slKjsqd5vngRUubVtegmAiAAn4AvLDdYHEgTGqrCCHwbXf1W8LndYZsMeYVwQN8ipw==";
