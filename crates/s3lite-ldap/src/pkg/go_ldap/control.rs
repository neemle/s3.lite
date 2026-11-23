use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::control_string::ControlString;

// ------------------------------------------------------------------------------------------------
// Search types
// ------------------------------------------------------------------------------------------------

/// Control - LDAP request/response control marker.
pub trait Control: Send + Sync {
    fn get_control_type(&self) -> String;
    /// The ControlString view of this control (the only kind the client can send).
    fn as_control_string(&self) -> Option<&ControlString> {
        None
    }
}
