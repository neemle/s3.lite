use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::relative_dn::RelativeDN;

/// DN - a distinguished name made of RDNs (most specific first, as written).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DN {
    pub rd_ns: Vec<RelativeDN>,
}

impl DN {
/// Equal returns true if the DNs are equal as defined by rfc4517 4.2.15 (distinguishedNameMatch).
    pub fn equal(&self, other: &DN) -> bool {
        if self.rd_ns.len() != other.rd_ns.len() {
            return false;
        }
        for i in 0..self.rd_ns.len() {
            if !self.rd_ns[i].equal(&other.rd_ns[i]) {
                return false;
            }
        }
        true
    }

/// EqualFold returns true if the DNs are equal ignoring case.
    pub fn equal_fold(&self, other: &DN) -> bool {
        if self.rd_ns.len() != other.rd_ns.len() {
            return false;
        }
        for i in 0..self.rd_ns.len() {
            if !self.rd_ns[i].equal_fold(&other.rd_ns[i]) {
                return false;
            }
        }
        true
    }

/// AncestorOf returns true if the other DN consists of at least one RDN followed by all the RDNs of the current DN.
    /// "ou=widgets,o=acme.com" is an ancestor of "ou=sprockets,ou=widgets,o=acme.com"
    pub fn ancestor_of(&self, other: &DN) -> bool {
        if self.rd_ns.len() >= other.rd_ns.len() {
            return false;
        }
        // Take the last `len(d.RDNs)` RDNs from the other DN to compare against
        let other_rd_ns = &other.rd_ns[other.rd_ns.len() - self.rd_ns.len()..];
        for i in 0..self.rd_ns.len() {
            if !self.rd_ns[i].equal(&other_rd_ns[i]) {
                return false;
            }
        }
        true
    }

/// AncestorOfFold is AncestorOf ignoring case.
    pub fn ancestor_of_fold(&self, other: &DN) -> bool {
        if self.rd_ns.len() >= other.rd_ns.len() {
            return false;
        }
        let other_rd_ns = &other.rd_ns[other.rd_ns.len() - self.rd_ns.len()..];
        for i in 0..self.rd_ns.len() {
            if !self.rd_ns[i].equal_fold(&other_rd_ns[i]) {
                return false;
            }
        }
        true
    }

/// String returns a normalized string representation of this DN which is the
    /// join of all attributes (sorted in the order they were parsed) with escaped values.
    pub fn string(&self) -> String {
        self.rd_ns.iter().map(RelativeDN::string).collect::<Vec<_>>().join(",")
    }
}

impl fmt::Display for DN {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string())
    }
}
