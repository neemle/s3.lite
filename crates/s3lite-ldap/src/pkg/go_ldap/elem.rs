use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::decode_enc::decode_elem;

/// A decoded BER element (borrowing its contents from the input buffer).
#[derive(Clone, Copy, Debug)]
pub(super) struct Elem<'a> {
    pub tag: u8,
    pub content: &'a [u8],
}

impl<'a> Elem<'a> {
/// Splits the contents into child elements.
    pub(crate) fn children(&self) -> Result<Vec<Elem<'a>>> {
        let mut rest = self.content;
        let mut out = Vec::new();
        while !rest.is_empty() {
            let (element, remaining) = decode_elem(rest)?;
            out.push(element);
            rest = remaining;
        }
        Ok(out)
    }

pub fn int(&self) -> Result<i64> {
        if self.content.is_empty() || self.content.len() > 8 {
            return Err(anyhow!("ber: bad integer length {}", self.content.len()));
        }
        let mut value: i64 = if self.content[0] & 0x80 != 0 { -1 } else { 0 };
        for byte in self.content {
            value = (value << 8) | *byte as i64;
        }
        Ok(value)
    }

pub fn string(&self) -> String {
        String::from_utf8_lossy(self.content).into_owned()
    }
}
