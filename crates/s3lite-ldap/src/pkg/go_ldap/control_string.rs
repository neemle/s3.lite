use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::control::Control;

/// ControlString - simple control carrying an OID and an optional string value.
#[derive(Clone, Debug, Default)]
pub struct ControlString {
    pub control_type: String,
    pub criticality: bool,
    pub control_value: String,
}

impl Control for ControlString {
    fn get_control_type(&self) -> String {
        self.control_type.clone()
    }
    fn as_control_string(&self) -> Option<&ControlString> {
        Some(self)
    }
}
