use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

// ------------------------------------------------------------------------------------------------
// Connection (network client: stubbed)
// ------------------------------------------------------------------------------------------------

/// DialOpt - options for Dial*.
#[derive(Clone)]
pub enum DialOpt {
    /// TLS client configuration (for ldaps:// and StartTLS)
    TLSConfig(Arc<rustls::ClientConfig>),
    /// Skip server certificate verification
    InsecureSkipVerify(bool),
    /// Connect timeout
    Timeout(Duration),
}
