//! The configuration the HTTP stack maps onto rustls (server side and client side).
use crate::cert::TlsCertificate;
use anyhow::Result;
use rustls::RootCertStore;
use std::sync::Arc;

/// What a certificate callback learns about the connection: the SNI name and the local address host (the part of the
/// ClientHello rustls does not hand to a resolver).
#[derive(Clone, Debug, Default)]
pub struct ClientHelloInfo {
    pub server_name: String,
    pub local_addr: String,
}

/// The server certificate of a connection, by SNI and local address (hot reloaded certificates).
pub type GetCertificateFunc = Arc<dyn Fn(&ClientHelloInfo) -> Result<Arc<TlsCertificate>> + Send + Sync>;

/// The client certificate to present when a server asks for one.
pub type GetClientCertificateFunc = Arc<dyn Fn() -> Result<Arc<TlsCertificate>> + Send + Sync>;

/// A server's policy for client certificates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClientAuth {
    /// No certificate is requested.
    #[default]
    None,
    /// A certificate is requested and not checked by the handshake (the application checks it).
    Request,
    /// A certificate is required and not checked by the handshake.
    RequireAny,
    /// A certificate that is given must chain to `client_cas`.
    VerifyIfGiven,
    /// A certificate is required and must chain to `client_cas`.
    RequireAndVerify,
}

/// The lowest TLS version a server accepts (rustls implements TLS 1.2 and 1.3 only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TlsVersion {
    #[default]
    Tls12,
    Tls13,
}

/// Server side TLS settings. A static `certificate` or a `get_certificate` callback must be set.
#[derive(Clone, Default)]
pub struct ServerTlsConfig {
    pub certificate: Option<Arc<TlsCertificate>>,
    pub get_certificate: Option<GetCertificateFunc>,
    pub client_auth: ClientAuth,
    pub client_cas: Option<RootCertStore>,
    /// IANA ids of the allowed TLS 1.2 suites (TLS 1.3 suites are always on); empty = all.
    pub cipher_suites: Vec<u16>,
    pub alpn_protocols: Vec<String>,
    pub min_version: TlsVersion,
}

impl std::fmt::Debug for ServerTlsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerTlsConfig")
            .field("client_auth", &self.client_auth)
            .field("min_version", &self.min_version)
            .field("alpn_protocols", &self.alpn_protocols)
            .finish_non_exhaustive()
    }
}

/// Client side TLS settings (`RootCAs: None` = the system roots).
#[derive(Clone, Default)]
pub struct TlsConfig {
    pub root_c_as: Option<RootCertStore>,
    /// Only restricts the TLS 1.2 suites.
    pub cipher_suites: Vec<u16>,
    /// Capacity of the in-memory session cache (0 = off).
    pub client_session_cache: usize,
    pub insecure_skip_verify: bool,
    pub get_client_certificate: Option<GetClientCertificateFunc>,
}

impl std::fmt::Debug for TlsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsConfig").field("InsecureSkipVerify", &self.insecure_skip_verify).finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod config_tests;
