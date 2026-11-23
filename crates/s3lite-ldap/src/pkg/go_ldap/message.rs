use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

// A decoded LDAPMessage: id, protocolOp (tag + raw contents), controls.
pub(super) struct Message {
    pub(super) id: i32,
    pub(super) op_tag: u8,
    pub(super) op_content: Vec<u8>,
    pub(super) controls: Vec<(String, bool, Vec<u8>)>,
}
