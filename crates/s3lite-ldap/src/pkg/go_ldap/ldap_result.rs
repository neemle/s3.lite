use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::constants_scope::{ERROR_UNEXPECTED_RESPONSE, LDAP_RESULT_SUCCESS};
use crate::pkg::go_ldap::error_fold::{ldap_result_code_map, new_error};
use crate::pkg::go_ldap::elem::Elem;

// ------------------------------------------------------------------------------------------------
// LDAP result decoding
// ------------------------------------------------------------------------------------------------

pub(super) struct LDAPResult {
    pub(super) code: u16,
    pub(super) matched_dn: String,
    pub(super) message: String,
    pub(super) referrals: Vec<String>,
}

impl LDAPResult {
pub(super) fn parse(op: &Elem<'_>) -> Result<LDAPResult> {
        let k = op.children()?;
        if k.len() < 3 {
            return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: malformed LDAPResult"));
        }
        let mut referrals = Vec::new();
        for element in &k[3..] {
            if element.tag == 0xa3 {
                // a referral list that does not decode is no referral
                referrals = element.children().map(|referral| referral.iter().map(super::Elem::string).collect()).unwrap_or_default();
            }
        }
        Ok(LDAPResult { code: k[0].int()? as u16, matched_dn: k[1].string(), message: k[2].string(), referrals })
    }

pub(super) fn check(&self) -> Result<()> {
        if self.code == LDAP_RESULT_SUCCESS {
            return Ok(());
        }
        let desc = if self.message.is_empty() { ldap_result_code_map(self.code).unwrap_or("").to_string() } else { self.message.clone() };
        Err(anyhow::Error::new(super::Error { err: Some(desc), result_code: self.code, matched_dn: self.matched_dn.clone() }))
    }
}

impl fmt::Display for LDAPResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LDAP Result Code {} {:?}: {}", self.code, ldap_result_code_map(self.code).unwrap_or(""), self.message)
    }
}
