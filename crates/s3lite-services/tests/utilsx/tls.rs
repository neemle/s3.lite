//! The server TLS configuration: what the environment of the node shapes in it.
use s3lite_services::cmd::new_tls_config;
use s3lite_services::internal::crypto;
use s3lite_services::pkg::certs::GetCertificateFunc;
use std::sync::Arc;

/// The variables are process wide: the tests of this binary that set them run one after the other.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const IDENTITY_TLS: &str = "S3LITE_IDENTITY_TLS_ENABLE";
const SECURE_CIPHERS: &str = "S3LITE_API_SECURE_CIPHERS";

fn certificate_source() -> GetCertificateFunc {
    Arc::new(|_hello| Err(anyhow::anyhow!("no certificate in this test")))
}

/// Runs with the variables set (or removed) and puts them back.
fn with_env<Run: FnOnce()>(identity_tls: Option<&str>, secure_ciphers: Option<&str>, run: Run) {
    let _serial = SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let set = |name: &str, value: Option<&str>| {
        // SAFETY: the tests of this binary that read these variables hold the lock above.
        unsafe {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    };
    set(IDENTITY_TLS, identity_tls);
    set(SECURE_CIPHERS, secure_ciphers);
    run();
    set(IDENTITY_TLS, None);
    set(SECURE_CIPHERS, None);
}

#[test]
fn without_a_certificate_source_there_is_no_tls() {
    with_env(None, None, || assert!(new_tls_config(None).is_none()));
}

#[test]
fn by_default_the_server_speaks_tls_twelve_up_with_the_secure_ciphers_and_asks_for_no_client_certificate() {
    with_env(None, None, || {
        let config = new_tls_config(Some(certificate_source())).expect("a configuration");
        assert_eq!(format!("{:?}", config.min_version), "Tls12");
        assert_eq!(config.alpn_protocols, vec!["http/1.1".to_string(), "h2".to_string()]);
        assert_eq!(format!("{:?}", config.client_auth), "None");
        assert_eq!(config.cipher_suites, crypto::tls_ciphers());
        assert!(config.get_certificate.is_some());
    });
}

#[test]
fn the_identity_provider_of_client_certificates_makes_the_server_request_one() {
    with_env(Some("on"), None, || {
        let config = new_tls_config(Some(certificate_source())).expect("a configuration");
        assert_eq!(format!("{:?}", config.client_auth), "Request");
    });
    with_env(Some("off"), None, || {
        let config = new_tls_config(Some(certificate_source())).expect("a configuration");
        assert_eq!(format!("{:?}", config.client_auth), "None");
    });
}

#[test]
fn turning_the_secure_ciphers_off_allows_the_backward_compatible_ones() {
    with_env(None, Some("off"), || {
        let config = new_tls_config(Some(certificate_source())).expect("a configuration");
        assert_eq!(config.cipher_suites, crypto::tls_ciphers_backward_compatible());
        assert!(config.cipher_suites.len() > crypto::tls_ciphers().len());
    });
    with_env(None, Some("on"), || {
        let config = new_tls_config(Some(certificate_source())).expect("a configuration");
        assert_eq!(config.cipher_suites, crypto::tls_ciphers());
    });
}
