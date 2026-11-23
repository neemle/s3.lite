use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

/// EntryAttribute - holds a single attribute.
#[derive(Clone, Debug, Default)]
pub struct EntryAttribute {
    /// Name is the name of the attribute
    pub name: String,
    /// Values contain the string values of the attribute
    pub values: Vec<String>,
    /// ByteValues contain the raw values of the attribute
    pub byte_values: Vec<Vec<u8>>,
}
