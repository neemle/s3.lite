//! The rustls client configuration of the `tls_*` settings.
use crate::{KafkaError, Result, TlsSettings};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::sync::Arc;

fn tls_err(e: impl std::fmt::Display) -> KafkaError {
    KafkaError::Tls(e.to_string())
}

fn root_store(pem: &Option<Vec<u8>>) -> RootCertStore {
    let mut roots = RootCertStore::empty();
    match pem {
        Some(pem) => {
            for c in rustls_pemfile::certs(&mut &pem[..]).flatten() {
                let _ = roots.add(c);
            }
        }
        None => {
            for c in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(c);
            }
        }
    }
    roots
}

type Identity = (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>);

fn client_identity(t: &TlsSettings) -> Result<Option<Identity>> {
    if t.client_cert_file.is_empty() || t.client_key_file.is_empty() {
        return Ok(None);
    }
    let cert_pem = std::fs::read(&t.client_cert_file).map_err(tls_err)?;
    let key_pem = std::fs::read(&t.client_key_file).map_err(tls_err)?;
    let certs: Vec<CertificateDer<'static>> = rustls_pemfile::certs(&mut &cert_pem[..]).flatten().collect();
    let key = rustls_pemfile::private_key(&mut &key_pem[..])
        .map_err(tls_err)?
        .ok_or_else(|| KafkaError::Tls(format!("no private key in {}", t.client_key_file)))?;
    Ok(Some((certs, key)))
}

/// Builds the client configuration: server verification against the given roots (or the system roots), no verification
/// at all with `skip_verify`, and the client certificate when both files are set.
pub(crate) fn client_config(t: &TlsSettings) -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(tls_err)?;
    let builder = if t.skip_verify {
        let verifier = NoVerify(provider.signature_verification_algorithms);
        builder.dangerous().with_custom_certificate_verifier(Arc::new(verifier))
    } else {
        builder.with_root_certificates(root_store(&t.root_cas_pem))
    };
    let cfg = match client_identity(t)? {
        Some((certs, key)) => builder.with_client_auth_cert(certs, key).map_err(tls_err)?,
        None => builder.with_no_client_auth(),
    };
    Ok(Arc::new(cfg))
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

    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0)
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}
