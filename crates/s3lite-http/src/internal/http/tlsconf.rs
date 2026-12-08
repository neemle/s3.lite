//! Rust-only: maps the `s3lite-tlskit` configuration (ServerTlsConfig / TlsConfig) onto rustls, the TLS
//! engine of this port. Used by the HTTP server bridge (server.rs) and the client transport (transports.rs).
//!
//! `cipher_suites` only restricts TLS 1.2 suites (as in the reference, TLS 1.3 suites are not configurable); rustls
//! implements TLS 1.2 and 1.3 only.
#![warn(unused_must_use)]
use super::WireVerifier;
use anyhow::{anyhow, bail, Result};
use std::sync::Arc;
pub use s3lite_tlskit::TlsConfig;
use s3lite_tlskit::{ClientAuth, ClientHelloInfo, GetCertificateFunc, ServerTlsConfig, TlsCertificate, TlsConnInfo, TlsVersion};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme, SupportedCipherSuite, SupportedProtocolVersion};

// TlsCertificate (DER chain + private key) as handed out by certs::Manager.
pub(crate) type TlsCert = TlsCertificate;

// GetClientCertificateFunc - `func(*tls.CertificateRequestInfo) (*tls.Certificate, error)`.
pub use s3lite_tlskit::GetClientCertificateFunc;

fn provider(cipher_suites: &[u16]) -> Arc<CryptoProvider> {
    let mut crypto_provider = aws_lc_rs::default_provider();
    // tls.Config.CipherSuites: only applies to TLS 1.0-1.2, TLS 1.3 suites are always enabled.
    crypto_provider.cipher_suites.retain(|suite| match suite {
        SupportedCipherSuite::Tls13(_) => true,
        SupportedCipherSuite::Tls12(_) => cipher_suites.is_empty() || cipher_suites.contains(&u16::from(suite.suite())),
    });
    Arc::new(crypto_provider)
}

fn protocol_versions(min: TlsVersion) -> Vec<&'static SupportedProtocolVersion> {
    let mut versions: Vec<&'static SupportedProtocolVersion> = Vec::new();
    if min <= TlsVersion::Tls12 {
        versions.push(&rustls::version::TLS12);
    }
    versions.push(&rustls::version::TLS13);
    versions
}

// certKeyCache - turns a loaded TlsCertificate into a rustls CertifiedKey once per (re)load of the certificate.
#[derive(Default)]
pub(crate) struct CertKeyCache {
    entries: parking_lot::Mutex<Vec<(Arc<TlsCert>, Arc<CertifiedKey>)>>,
}

impl CertKeyCache {
    pub fn get(&self, crypto_provider: &CryptoProvider, certificate: &Arc<TlsCert>) -> Result<Arc<CertifiedKey>> {
        let mut entries = self.entries.lock();
        if let Some((_, ck)) = entries.iter().find(|(cached, _)| Arc::ptr_eq(cached, certificate)) {
            return Ok(ck.clone());
        }
        let key = certificate.private_key.as_ref().ok_or_else(|| anyhow!("tls: certificate has no private key"))?.clone_key();
        let signer = crypto_provider.key_provider.load_private_key(key).map_err(|error| anyhow!("tls: failed to parse private key: {}", error))?;
        let ck = Arc::new(CertifiedKey::new(certificate.certificate.clone(), signer));
        if entries.len() >= 8 {
            entries.remove(0); // certificates are reloaded rarely, keep only the latest few
        }
        entries.push((certificate.clone(), ck.clone()));
        Ok(ck)
    }
}

// ---- server side ----

#[derive(Debug)]
struct FixedCert(Arc<CertifiedKey>);

impl rustls::server::ResolvesServerCert for FixedCert {
    fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
}

// acceptAnyClientCert - tls.RequestClientCert / RequireAnyClientCert: the certificate is requested but not
// verified by the handshake (the STS handler verifies the chain itself).
#[derive(Debug)]
struct AcceptAnyClientCert {
    mandatory: bool,
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for AcceptAnyClientCert {
    fn offer_client_auth(&self) -> bool {
        true
    }
    fn client_auth_mandatory(&self) -> bool {
        self.mandatory
    }
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> std::result::Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

// serverTls - the rustls server side of a crypto/tls Config. Certificates are picked per connection (so that
// certs.Manager sees the SNI *and* the local address, as ClientHelloInfo.Conn.LocalAddr() allows).
pub struct ServerTls {
    base: Arc<rustls::ServerConfig>,
    provider: Arc<CryptoProvider>,
    get_cert: Option<GetCertificateFunc>,
    keys: CertKeyCache,
}

// The verification of the client certificates the config asks for.
fn with_client_auth(
    config: &ServerTlsConfig,
    crypto_provider: &Arc<CryptoProvider>,
    builder: rustls::ConfigBuilder<rustls::ServerConfig, rustls::WantsVerifier>,
) -> Result<rustls::ConfigBuilder<rustls::ServerConfig, rustls::server::WantsServerCert>> {
    Ok(match config.client_auth {
        ClientAuth::None => builder.with_no_client_auth(),
        ClientAuth::Request | ClientAuth::RequireAny => builder.with_client_cert_verifier(Arc::new(AcceptAnyClientCert {
            mandatory: config.client_auth == ClientAuth::RequireAny,
            algs: crypto_provider.signature_verification_algorithms,
        })),
        ClientAuth::VerifyIfGiven | ClientAuth::RequireAndVerify => {
            let roots = config.client_cas.clone().unwrap_or_else(rustls::RootCertStore::empty);
            let mut verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), crypto_provider.clone());
            if config.client_auth == ClientAuth::VerifyIfGiven {
                verifier = verifier.allow_unauthenticated();
            }
            builder.with_client_cert_verifier(verifier.build().map_err(|error| anyhow!("tls: {}", error))?)
        }
    })
}

impl ServerTls {
    pub fn new(config: &ServerTlsConfig) -> Result<ServerTls> {
        let crypto_provider = provider(&config.cipher_suites);
        // TLS 1.3 stays whatever the cipher suites are, so the versions are always usable: only the client authentication can fail
        let builder = rustls::ServerConfig::builder_with_provider(crypto_provider.clone())
            .with_protocol_versions(&protocol_versions(config.min_version))
            .map_err(anyhow::Error::from)
            .and_then(|builder| with_client_auth(config, &crypto_provider, builder))?;
        let keys = CertKeyCache::default();
        let static_ = match (&config.certificate, &config.get_certificate) {
            (Some(certificate), None) => Some(keys.get(&crypto_provider, certificate)?),
            _ => None,
        };
        if static_.is_none() && config.get_certificate.is_none() {
            bail!("tls: neither certificate nor get_certificate set in the config");
        }
        let mut base = builder.with_cert_resolver(match &static_ {
            Some(ck) => Arc::new(FixedCert(ck.clone())) as Arc<dyn rustls::server::ResolvesServerCert>,
            // the certificate of a connection comes from `config_for`, which replaces this resolver
            None => Arc::new(rustls::server::ResolvesServerCertUsingSni::new()),
        });
        base.alpn_protocols = config.alpn_protocols.iter().map(|protocol| protocol.as_bytes().to_vec()).collect();
        Ok(ServerTls { base: Arc::new(base), provider: crypto_provider, get_cert: config.get_certificate.clone(), keys })
    }

    // configFor - the config of a connection whose ClientHello asked for `info.ServerName` on `info.LocalAddr`.
    pub(crate) fn config_for(&self, info: &ClientHelloInfo) -> Result<Arc<rustls::ServerConfig>> {
        let get_cert = match &self.get_cert {
            Some(config) => config,
            None => return Ok(self.base.clone()),
        };
        let cert = get_cert(info)?;
        let ck = self.keys.get(&self.provider, &cert)?;
        let mut config = (*self.base).clone();
        config.cert_resolver = Arc::new(FixedCert(ck));
        Ok(Arc::new(config))
    }
}

// connectionState - the state of an established server connection.
pub(crate) fn connection_state(common_state: &rustls::CommonState, server_name: &str) -> TlsConnInfo {
    TlsConnInfo {
        version: common_state.protocol_version().map(u16::from).unwrap_or(0),
        handshake_complete: !common_state.is_handshaking(),
        cipher_suite: common_state.negotiated_cipher_suite().map(|suite| u16::from(suite.suite())).unwrap_or(0),
        negotiated_protocol: common_state.alpn_protocol().map(|protocol| String::from_utf8_lossy(protocol).to_string()).unwrap_or_default(),
        server_name: server_name.to_string(),
        peer_certificates: common_state.peer_certificates().map(|certificates| certificates.iter().map(|certificate| certificate.clone().into_owned()).collect()).unwrap_or_default(),
    }
}

// ---- client side ----

// skipVerify - tls.Config.InsecureSkipVerify.
#[derive(Debug)]
struct SkipVerify(rustls::crypto::WebPkiSupportedAlgorithms);

impl ServerCertVerifier for SkipVerify {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> std::result::Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

// clientCertResolver - tls.Config.GetClientCertificate.
struct ClientCertResolver {
    get: GetClientCertificateFunc,
    provider: Arc<CryptoProvider>,
    keys: CertKeyCache,
}

impl std::fmt::Debug for ClientCertResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("clientCertResolver")
    }
}

impl rustls::client::ResolvesClientCert for ClientCertResolver {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        let certificate = (self.get)().ok()?;
        self.keys.get(&self.provider, &certificate).ok()
    }
    fn has_certs(&self) -> bool {
        true
    }
}

// withGoVerifier - server certificates are checked against `roots` (webpki); a rejection reads like the reference's
// crypto/x509.
fn with_wire_verifier(
    builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>,
    roots: rustls::RootCertStore,
    crypto_provider: &Arc<CryptoProvider>,
) -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert> {
    let roots = Arc::new(roots);
    match rustls::client::WebPkiServerVerifier::builder_with_provider(roots.clone(), crypto_provider.clone()).build() {
        Ok(inner) => builder.dangerous().with_custom_certificate_verifier(Arc::new(WireVerifier { inner })),
        Err(_) => builder.with_root_certificates(roots), // no usable root: every certificate is rejected
    }
}

// RootsClientConfig - a client config that trusts exactly `roots` (the grid: `&tls.Config{RootCAs: globalRootCAs}`).
pub fn roots_client_config(roots: rustls::RootCertStore) -> rustls::ClientConfig {
    let crypto_provider = Arc::new(aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(crypto_provider.clone()).with_protocol_versions(rustls::DEFAULT_VERSIONS);
    with_wire_verifier(builder.expect("default TLS versions"), roots, &crypto_provider).with_no_client_auth()
}

// NewClientConfig - the rustls client config of an http.TlsConfig. `h2` = http.Transport.ForceAttemptHTTP2.
// A nil RootCAs means the system roots.
pub fn new_client_config(config: &TlsConfig, h2: bool) -> Result<rustls::ClientConfig> {
    let crypto_provider = provider(&config.cipher_suites);
    // TLS 1.3 stays whatever the cipher suites are, so the default versions are always usable
    rustls::ClientConfig::builder_with_provider(crypto_provider.clone())
        .with_protocol_versions(rustls::DEFAULT_VERSIONS)
        .map(|builder| client_config(config, h2, crypto_provider, builder))
        .map_err(anyhow::Error::from)
}

fn client_config(config: &TlsConfig, h2: bool, crypto_provider: Arc<CryptoProvider>, builder: rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>) -> rustls::ClientConfig {
    let builder = if config.insecure_skip_verify {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(SkipVerify(crypto_provider.signature_verification_algorithms)))
    } else {
        let roots = match &config.root_c_as {
            Some(root_certificates) => root_certificates.clone(),
            None => crate::pkg::certs::get_root_c_as("").unwrap_or_default().to_root_cert_store(),
        };
        with_wire_verifier(builder, roots, &crypto_provider)
    };
    let mut certificate = match &config.get_client_certificate {
        Some(get) => builder.with_client_cert_resolver(Arc::new(ClientCertResolver { get: get.clone(), provider: crypto_provider, keys: CertKeyCache::default() })),
        None => builder.with_no_client_auth(),
    };
    if config.client_session_cache > 0 {
        certificate.resumption = rustls::client::Resumption::in_memory_sessions(config.client_session_cache);
    }
    certificate.alpn_protocols = if h2 { vec![b"h2".to_vec(), b"http/1.1".to_vec()] } else { vec![b"http/1.1".to_vec()] };
    certificate
}

#[cfg(test)]
mod tests;
