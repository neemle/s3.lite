//! Rust-only: maps the `s3lite-tlskit` configuration (ServerTlsConfig / TlsConfig) onto rustls, the TLS
//! engine of this port. Used by the HTTP server bridge (server.rs) and the client transport (transports.rs).
//!
//! `cipher_suites` only restricts TLS 1.2 suites (as in Go, TLS 1.3 suites are not configurable); rustls implements
//! TLS 1.2 and 1.3 only.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::goVerifier;
use anyhow::{anyhow, bail, Error, Result};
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
pub type TlsCert = TlsCertificate;

// GetClientCertificateFunc - `func(*tls.CertificateRequestInfo) (*tls.Certificate, error)`.
pub use s3lite_tlskit::GetClientCertificateFunc;

fn provider(cipherSuites: &[u16]) -> Arc<CryptoProvider> {
    let mut p = aws_lc_rs::default_provider();
    // tls.Config.CipherSuites: only applies to TLS 1.0-1.2, TLS 1.3 suites are always enabled.
    p.cipher_suites.retain(|s| match s {
        SupportedCipherSuite::Tls13(_) => true,
        SupportedCipherSuite::Tls12(_) => cipherSuites.is_empty() || cipherSuites.contains(&u16::from(s.suite())),
    });
    Arc::new(p)
}

fn protocolVersions(min: TlsVersion) -> Vec<&'static SupportedProtocolVersion> {
    let mut v: Vec<&'static SupportedProtocolVersion> = Vec::new();
    if min <= TlsVersion::Tls12 {
        v.push(&rustls::version::TLS12);
    }
    v.push(&rustls::version::TLS13);
    v
}

// certKeyCache - turns a loaded TlsCertificate into a rustls CertifiedKey once per (re)load of the certificate.
#[derive(Default)]
pub struct certKeyCache {
    entries: parking_lot::Mutex<Vec<(Arc<TlsCert>, Arc<CertifiedKey>)>>,
}

impl certKeyCache {
    pub fn get(&self, p: &CryptoProvider, c: &Arc<TlsCert>) -> Result<Arc<CertifiedKey>> {
        let mut g = self.entries.lock();
        if let Some((_, ck)) = g.iter().find(|(a, _)| Arc::ptr_eq(a, c)) {
            return Ok(ck.clone());
        }
        let key = c.PrivateKey.as_ref().ok_or_else(|| anyhow!("tls: certificate has no private key"))?.clone_key();
        let signer = p.key_provider.load_private_key(key).map_err(|e| anyhow!("tls: failed to parse private key: {}", e))?;
        let ck = Arc::new(CertifiedKey::new(c.Certificate.clone(), signer));
        if g.len() >= 8 {
            g.remove(0); // certificates are reloaded rarely, keep only the latest few
        }
        g.push((c.clone(), ck.clone()));
        Ok(ck)
    }
}

// ---- server side ----

#[derive(Debug)]
struct fixedCert(Arc<CertifiedKey>);

impl rustls::server::ResolvesServerCert for fixedCert {
    fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
}

#[derive(Debug)]
struct noCert;

impl rustls::server::ResolvesServerCert for noCert {
    fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        None
    }
}

// acceptAnyClientCert - tls.RequestClientCert / RequireAnyClientCert: the certificate is requested but not
// verified by the handshake (the STS handler verifies the chain itself).
#[derive(Debug)]
struct acceptAnyClientCert {
    mandatory: bool,
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for acceptAnyClientCert {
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
// certs.Manager sees the SNI *and* the local address, as Go's ClientHelloInfo.Conn.LocalAddr() allows).
pub struct serverTls {
    base: Arc<rustls::ServerConfig>,
    provider: Arc<CryptoProvider>,
    getCert: Option<GetCertificateFunc>,
    static_: Option<Arc<CertifiedKey>>,
    keys: certKeyCache,
}

impl serverTls {
    pub fn new(cfg: &ServerTlsConfig) -> Result<serverTls> {
        let p = provider(&cfg.cipher_suites);
        let builder = rustls::ServerConfig::builder_with_provider(p.clone())
            .with_protocol_versions(&protocolVersions(cfg.min_version))
            .map_err(|e| anyhow!("tls: {}", e))?;
        let builder = match cfg.client_auth {
            ClientAuth::None => builder.with_no_client_auth(),
            ClientAuth::Request | ClientAuth::RequireAny => builder.with_client_cert_verifier(Arc::new(acceptAnyClientCert {
                mandatory: cfg.client_auth == ClientAuth::RequireAny,
                algs: p.signature_verification_algorithms,
            })),
            ClientAuth::VerifyIfGiven | ClientAuth::RequireAndVerify => {
                let roots = cfg.client_cas.clone().unwrap_or_else(rustls::RootCertStore::empty);
                let mut vb = rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), p.clone());
                if cfg.client_auth == ClientAuth::VerifyIfGiven {
                    vb = vb.allow_unauthenticated();
                }
                builder.with_client_cert_verifier(vb.build().map_err(|e| anyhow!("tls: {}", e))?)
            }
        };
        let keys = certKeyCache::default();
        let static_ = match (&cfg.certificate, &cfg.get_certificate) {
            (Some(c), None) => Some(keys.get(&p, c)?),
            _ => None,
        };
        if static_.is_none() && cfg.get_certificate.is_none() {
            bail!("tls: neither certificate nor get_certificate set in the config");
        }
        let mut base = builder.with_cert_resolver(match &static_ {
            Some(ck) => Arc::new(fixedCert(ck.clone())) as Arc<dyn rustls::server::ResolvesServerCert>,
            None => Arc::new(noCert),
        });
        base.alpn_protocols = cfg.alpn_protocols.iter().map(|s| s.as_bytes().to_vec()).collect();
        Ok(serverTls { base: Arc::new(base), provider: p, getCert: cfg.get_certificate.clone(), static_, keys })
    }

    // configForHello - configFor for a ClientHello that asked for `serverName` on local address `localAddr` (host part).
    pub fn configForHello(&self, serverName: &str, localAddr: &str) -> Result<Arc<rustls::ServerConfig>> {
        self.configFor(&ClientHelloInfo { ServerName: serverName.to_string(), LocalAddr: localAddr.to_string() })
    }

    // configFor - the config of a connection whose ClientHello asked for `info.ServerName` on `info.LocalAddr`.
    pub fn configFor(&self, info: &ClientHelloInfo) -> Result<Arc<rustls::ServerConfig>> {
        let getCert = match &self.getCert {
            Some(g) => g,
            None => return Ok(self.base.clone()),
        };
        let cert = getCert(info)?;
        let ck = self.keys.get(&self.provider, &cert)?;
        let mut c = (*self.base).clone();
        c.cert_resolver = Arc::new(fixedCert(ck));
        Ok(Arc::new(c))
    }
}

// connectionState - the state of an established server connection.
pub fn connectionState(c: &rustls::CommonState, serverName: &str) -> TlsConnInfo {
    TlsConnInfo {
        version: c.protocol_version().map(u16::from).unwrap_or(0),
        handshake_complete: !c.is_handshaking(),
        cipher_suite: c.negotiated_cipher_suite().map(|s| u16::from(s.suite())).unwrap_or(0),
        negotiated_protocol: c.alpn_protocol().map(|p| String::from_utf8_lossy(p).to_string()).unwrap_or_default(),
        server_name: serverName.to_string(),
        peer_certificates: c.peer_certificates().map(|v| v.iter().map(|d| d.clone().into_owned()).collect()).unwrap_or_default(),
    }
}

// ---- client side ----

// skipVerify - tls.Config.InsecureSkipVerify.
#[derive(Debug)]
struct skipVerify(rustls::crypto::WebPkiSupportedAlgorithms);

impl ServerCertVerifier for skipVerify {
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
struct clientCertResolver {
    get: GetClientCertificateFunc,
    provider: Arc<CryptoProvider>,
    keys: certKeyCache,
}

impl std::fmt::Debug for clientCertResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("clientCertResolver")
    }
}

impl rustls::client::ResolvesClientCert for clientCertResolver {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        let c = (self.get)().ok()?;
        self.keys.get(&self.provider, &c).ok()
    }
    fn has_certs(&self) -> bool {
        true
    }
}

// withGoVerifier - server certificates are checked against `roots` (webpki); a rejection reads like Go's crypto/x509.
fn withGoVerifier(
    b: rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>,
    roots: rustls::RootCertStore,
    p: &Arc<CryptoProvider>,
) -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::client::WantsClientCert> {
    let roots = Arc::new(roots);
    match rustls::client::WebPkiServerVerifier::builder_with_provider(roots.clone(), p.clone()).build() {
        Ok(inner) => b.dangerous().with_custom_certificate_verifier(Arc::new(goVerifier { inner })),
        Err(_) => b.with_root_certificates(roots), // no usable root: every certificate is rejected
    }
}

// RootsClientConfig - a client config that trusts exactly `roots` (the grid: `&tls.Config{RootCAs: globalRootCAs}`).
pub fn RootsClientConfig(roots: rustls::RootCertStore) -> rustls::ClientConfig {
    let p = Arc::new(aws_lc_rs::default_provider());
    let b = rustls::ClientConfig::builder_with_provider(p.clone()).with_protocol_versions(rustls::DEFAULT_VERSIONS);
    withGoVerifier(b.expect("default TLS versions"), roots, &p).with_no_client_auth()
}

// NewClientConfig - the rustls client config of an http.TlsConfig. `h2` = http.Transport.ForceAttemptHTTP2.
// A nil RootCAs means the system roots, like in Go.
pub fn NewClientConfig(cfg: &TlsConfig, h2: bool) -> Result<rustls::ClientConfig> {
    let p = provider(&cfg.CipherSuites);
    let builder = rustls::ClientConfig::builder_with_provider(p.clone())
        .with_protocol_versions(rustls::DEFAULT_VERSIONS)
        .map_err(|e| anyhow!("tls: {}", e))?;
    let builder = if cfg.InsecureSkipVerify {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(skipVerify(p.signature_verification_algorithms)))
    } else {
        let roots = match &cfg.RootCAs {
            Some(r) => r.clone(),
            None => crate::pkg::certs::GetRootCAs("").unwrap_or_default().to_root_cert_store(),
        };
        withGoVerifier(builder, roots, &p)
    };
    let mut c = match &cfg.GetClientCertificate {
        Some(get) => builder.with_client_cert_resolver(Arc::new(clientCertResolver { get: get.clone(), provider: p, keys: certKeyCache::default() })),
        None => builder.with_no_client_auth(),
    };
    if cfg.ClientSessionCache > 0 {
        c.resumption = rustls::client::Resumption::in_memory_sessions(cfg.ClientSessionCache);
    }
    c.alpn_protocols = if h2 { vec![b"h2".to_vec(), b"http/1.1".to_vec()] } else { vec![b"http/1.1".to_vec()] };
    Ok(c)
}
