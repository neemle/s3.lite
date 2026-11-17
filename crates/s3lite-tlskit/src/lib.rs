//! s3lite-tlskit: the TLS vocabulary the other crates share, on top of `rustls` (engine, certificate chain check,
//! PEM and DER types from `rustls-pki-types`) and `x509-parser` (certificate fields). Rank R0, so the gostd
//! `net_http::Request` can carry a [`TlsConnInfo`] without a cycle.
//!
//! * [`ciphers`]: the server's cipher suite lists as IANA ids.
//! * [`cert`]: [`TlsCertificate`] (DER chain + key), PEM loading, root stores from DER lists.
//! * [`config`]: [`ServerTlsConfig`] and the client [`TlsConfig`] the HTTP stack maps onto rustls.
//! * [`peer`]: [`TlsConnInfo`] of an accepted connection, [`CertSummary`] of a certificate and the client
//!   certificate chain check of the STS certificate flow.
//!
//! Own code is limited to what no crate offers: the small data types above and the field summary (x509-parser hands
//! out raw structures); the handshake, the PEM grammar and the chain building are rustls / rustls-pki-types / webpki.
#![allow(non_snake_case)]

pub mod cert;
pub mod ciphers;
pub mod config;
pub mod peer;

pub use cert::{root_store_from_der, TlsCertificate};
pub use ciphers::{TLSCiphers, TLSCiphersBackwardCompatible};
pub use config::{
    ClientAuth, ClientHelloInfo, GetCertificateFunc, GetClientCertificateFunc, ServerTlsConfig, TlsConfig, TlsVersion,
};
pub use peer::{summarize, verify_client_chain, CertSummary, TlsConnInfo};
pub use rustls::{CipherSuite, RootCertStore};
