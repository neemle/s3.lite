//! The rustls client configuration of the `tls_*` settings.
use crate::{KafkaError, Result, TlsSettings};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::sync::Arc;

fn tls_err(error: impl std::fmt::Display) -> KafkaError {
    KafkaError::Tls(error.to_string())
}

fn root_store(pem: &Option<Vec<u8>>) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    match pem {
        Some(pem) => roots.add_parsable_certificates(CertificateDer::pem_slice_iter(pem).flatten()),
        None => roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs),
    };
    roots
}

type Identity = (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>);

fn client_identity(settings: &TlsSettings) -> Result<Option<Identity>> {
    if settings.client_cert_file.is_empty() || settings.client_key_file.is_empty() {
        return Ok(None);
    }
    let cert_pem = std::fs::read(&settings.client_cert_file).map_err(tls_err)?;
    let key_pem = std::fs::read(&settings.client_key_file).map_err(tls_err)?;
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_pem).flatten().collect();
    let key = PrivateKeyDer::from_pem_slice(&key_pem).map_err(|error| KafkaError::Tls(format!("private key in {}: {error}", settings.client_key_file)))?;
    Ok(Some((certs, key)))
}

/// Builds the client configuration: server verification against the given roots (or the system roots), no verification
/// at all with `skip_verify`, and the client certificate when both files are set.
pub(crate) fn client_config(settings: &TlsSettings) -> Result<Arc<ClientConfig>> {
    client_config_with(settings, Arc::new(aws_lc_rs::default_provider()))
}

/// [`client_config`] over the given crypto provider (one without usable cipher suites is an error).
fn client_config_with(settings: &TlsSettings, provider: Arc<CryptoProvider>) -> Result<Arc<ClientConfig>> {
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(tls_err)?;
    let builder = if settings.skip_verify {
        let verifier = NoVerify(provider.signature_verification_algorithms);
        builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier))
    } else {
        builder.with_root_certificates(root_store(&settings.root_cas_pem))
    };
    let config = match client_identity(settings)? {
        Some((certs, key)) => builder.with_client_auth_cert(certs, key).map_err(tls_err)?,
        None => builder.with_no_client_auth(),
    };
    Ok(Arc::new(config))
}

/// `tls_skip_verify`: accept any server certificate (the handshake signatures are still checked).
#[derive(Debug)]
struct NoVerify(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, certificate, signature, &self.0)
    }

    fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, certificate, signature, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

#[cfg(test)]
mod tests;
