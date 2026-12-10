use std::sync::Arc;
use rustls::pki_types::CertificateDer;
use crate::pkg::ldapv3::no_verify::NoVerify;

/// The client configuration builder over the aws-lc provider; that provider supports the safe default protocol versions.
pub(super) fn tls_builder() -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().expect("the aws-lc-rs provider supports the safe default protocol versions")
}

pub(crate) fn insecure_tls_config() -> Arc<rustls::ClientConfig> {
    let verifier = NoVerify(rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms);
    Arc::new(tls_builder().dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth())
}

pub(super) fn default_tls_config() -> Arc<rustls::ClientConfig> {
    // system trust store
    tls_config_from_certificates(rustls_native_certs::load_native_certs().certs)
}

pub(crate) fn tls_config_from_certificates(certs: Vec<CertificateDer<'static>>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(certs);
    tls_config_with_roots(roots)
}

/// The client configuration that trusts `roots` and sends no client certificate.
pub(crate) fn tls_config_with_roots(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    Arc::new(tls_builder().with_root_certificates(roots).with_no_client_auth())
}
