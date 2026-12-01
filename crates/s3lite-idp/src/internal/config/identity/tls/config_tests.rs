use super::*;
use crate::internal::config::settings_tests::kvs;
use s3lite_kernel::pkg::envname;

#[test]
fn tls_identity_ignores_the_skip_setting_until_sts_tls_is_enabled() {
    struct Clean;
    impl Drop for Clean {
        fn drop(&mut self) {
            envname::drop_override(ENV_IDENTITY_TLS_ENABLED);
            envname::drop_override(ENV_IDENTITY_TLS_SKIP_VERIFY);
        }
    }
    let _lock = env::lock_set_env();
    let _clean = Clean;
    envname::override_var(ENV_IDENTITY_TLS_ENABLED, None);
    envname::override_var(ENV_IDENTITY_TLS_SKIP_VERIFY, None);
    let disabled = lookup(&kvs(&[(SKIP_VERIFY, "on")])).unwrap();
    assert!(!disabled.enabled && !disabled.insecure_skip_verify);

    envname::override_var(ENV_IDENTITY_TLS_ENABLED, Some("on"));
    let normal = lookup(&DEFAULT_KVS).unwrap();
    assert!(normal.enabled && !normal.insecure_skip_verify);
    envname::override_var(ENV_IDENTITY_TLS_SKIP_VERIFY, Some("on"));
    let insecure = lookup(&DEFAULT_KVS).unwrap();
    assert!(insecure.enabled && insecure.insecure_skip_verify);

    envname::override_var(ENV_IDENTITY_TLS_SKIP_VERIFY, Some("sometimes"));
    assert!(lookup(&DEFAULT_KVS).is_err());
    envname::override_var(ENV_IDENTITY_TLS_ENABLED, Some("sometimes"));
    assert!(lookup(&DEFAULT_KVS).is_err());
    assert!(lookup(&kvs(&[("invalid-setting", "on")])).is_err());
}

#[test]
fn certificate_sessions_accept_the_expiry_endpoints_and_default() {
    let config = Config::default();
    for (input, seconds) in [("", 3600), ("900", 900), ("31536000", 31_536_000)] {
        assert_eq!(config.get_expiry_duration(input).unwrap(), Duration::from_secs(seconds));
    }
}

#[test]
fn certificate_sessions_refuse_expiry_outside_the_seconds_contract() {
    let config = Config::default();
    for input in ["-900", "899", "31536001", "1h"] {
        let error = config.get_expiry_duration(input).unwrap_err();
        assert!(matches!(
            error.downcast_ref(),
            Some(auth::CredentialError::InvalidTokenExpiry)
        ));
    }
}
