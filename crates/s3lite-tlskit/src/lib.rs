//! s3lite-tlskit: the TLS vocabulary the other crates share, on top of `rustls` (engine, certificate chain check,
//! PEM and DER types from `rustls-pki-types`) and `x509-parser` (certificate fields). Rank R0, so every crate above
//! can carry a [`TlsConnInfo`] without a cycle.
//!
//! * [`ciphers`]: the server's cipher suite lists as IANA ids.
//! * [`cert`]: [`TlsCertificate`] (DER chain + key) and PEM loading.
//! * [`config`]: [`ServerTlsConfig`] and the client [`TlsConfig`] the HTTP stack maps onto rustls.
//! * [`peer`]: [`TlsConnInfo`] of an accepted connection, [`CertSummary`] of a certificate and the client
//!   certificate chain check of the STS certificate flow.
//!
//! Own code is limited to what no crate offers: the small data types above and the field summary (x509-parser hands
//! out raw structures); the handshake, the PEM grammar and the chain building are rustls / rustls-pki-types / webpki.

pub mod cert;
pub mod ciphers;
pub mod config;
pub mod peer;

pub use cert::TlsCertificate;
pub use ciphers::{tls_ciphers, tls_ciphers_backward_compatible};
pub use config::{
    ClientAuth, ClientHelloInfo, GetCertificateFunc, GetClientCertificateFunc, ServerTlsConfig, TlsConfig, TlsVersion,
};
pub use peer::{summarize, verify_client_chain, CertSummary, TlsConnInfo};
pub use rustls::{CipherSuite, RootCertStore};

/// Installs the aws-lc-rs provider as the process-wide rustls crypto provider. rustls 0.23 cannot choose one by itself when
/// more than one backend is compiled in (aws-lc-rs and ring both are, through reqwest, tonic and the MQTT client), and then
/// every `ServerConfig::builder()` without an explicit provider panics. The server calls this once at start-up; tests that
/// reach such a builder call it too. A provider that is already installed stays.
pub fn install_default_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

#[cfg(test)]
mod it_tests;

#[cfg(test)]
mod provider_tests {
    #[test]
    fn the_default_provider_is_installed_once_and_a_second_call_leaves_it() {
        super::install_default_crypto_provider();
        super::install_default_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    }
}
