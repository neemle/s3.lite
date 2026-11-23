use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::error_fold::ldap_result_code_map;

// ------------------------------------------------------------------------------------------------
// Error
// ------------------------------------------------------------------------------------------------

/// Error - holds LDAP error information (Go: *ldap.Error).
#[derive(Clone, Debug, Default)]
pub struct Error {
    /// Err is the underlying error
    pub err: Option<String>,
    /// ResultCode is the LDAP error code
    pub result_code: u16,
    /// MatchedDN is the matchedDN returned if any
    pub matched_dn: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.err {
            Some(error) => write!(f, "LDAP Result Code {} {:?}: {}", self.result_code, ldap_result_code_map(self.result_code).unwrap_or(""), error),
            None => write!(f, "LDAP Result Code {} {:?}", self.result_code, ldap_result_code_map(self.result_code).unwrap_or("")),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
pub fn unwrap(&self) -> Option<&str> {
        self.err.as_deref()
    }
}
