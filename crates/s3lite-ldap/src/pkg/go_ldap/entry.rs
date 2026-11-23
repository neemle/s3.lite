use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::entry_attribute::EntryAttribute;

/// Entry - represents a single search result entry.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// DN is the distinguished name of the entry
    pub dn: String,
    /// Attributes are the returned attributes for the entry
    pub attributes: Vec<EntryAttribute>,
}
