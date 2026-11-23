use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::tls_dial::{decode_string, set_value};
use crate::pkg::go_ldap::attribute_type_and_value::AttributeTypeAndValue;
use crate::pkg::go_ldap::relative_dn::RelativeDN;
use crate::pkg::go_ldap::dn::DN;

// The state of ParseDN: the DN and RDN built so far, the pair being read and where its current part started.
pub(super) struct DnParser<'a> {
    pub(super) src: &'a str,
    pub(super) dn: DN,
    pub(super) rdn: RelativeDN,
    pub(super) attr: AttributeTypeAndValue,
    pub(super) escaping: bool,
    pub(super) start_pos: usize,
}

impl DnParser<'_> {
// feed - handles the byte `c` at position `i`.
    pub(super) fn feed(&mut self, i: usize, byte: u8) -> Result<()> {
        if self.escaping {
            self.escaping = false;
        } else if byte == b'\\' {
            self.escaping = true;
        } else if byte == b'=' && self.attr.type_.is_empty() {
            self.attr.type_ = decode_string(&self.src[self.start_pos..i])?;
            self.start_pos = i + 1;
        } else if matches!(byte, b',' | b'+' | b';') {
            self.end_pair(i, byte)?;
        }
        Ok(())
    }

// endPair - the type, value pair ends at the separator `c` at position `i`.
    fn end_pair(&mut self, i: usize, byte: u8) -> Result<()> {
        if self.attr.type_.is_empty() {
            return Err(anyhow!("incomplete type, value pair"));
        }
        self.attr.value = set_value(&self.src[self.start_pos..i])?;
        self.start_pos = i + 1;
        self.rdn.attributes.push(std::mem::take(&mut self.attr));
        if byte != b'+' {
            self.dn.rd_ns.push(std::mem::take(&mut self.rdn));
        }
        Ok(())
    }

// finish - the last pair runs to the end of the string.
    pub(super) fn finish(mut self) -> Result<DN> {
        if self.attr.type_.is_empty() {
            return Err(anyhow!("DN ended with incomplete type, value pair"));
        }
        self.attr.value = set_value(&self.src[self.start_pos..])?;
        self.rdn.attributes.push(self.attr);
        self.dn.rd_ns.push(self.rdn);
        Ok(self.dn)
    }
}
