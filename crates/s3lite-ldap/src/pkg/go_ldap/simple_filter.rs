use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::constants_application::{ATTR_OPERATORS, FILTER_EQUALITY_MATCH, FILTER_EXTENSIBLE_MATCH, FILTER_PRESENT, FILTER_SUBSTRINGS, TAG_OCTET_STRING, TAG_SEQUENCE};
use crate::pkg::go_ldap::decode_enc::{concat, enc_octets, filter_err, tlv};
use crate::pkg::go_ldap::compile_filter::{decode_escaped_symbols, substring_parts};
use crate::pkg::go_ldap::pkt::Pkt;
use crate::pkg::go_ldap::read_state::ReadState;

// The parts of a simple filter ("attr=value", "attr:dn:rule:=value", ...) as scanned from the string.
pub(super) struct SimpleFilter {
    pub(super) state: ReadState,
    pub(super) packet: Option<Pkt>,
    pub(super) attribute: String,
    pub(super) extensible_dn_attributes: bool,
    pub(super) extensible_matching_rule: String,
    pub(super) condition: String,
}

impl SimpleFilter {
pub(super) fn new() -> SimpleFilter {
        SimpleFilter {
            state: ReadState::Attr,
            packet: None,
            attribute: String::new(),
            extensible_dn_attributes: false,
            extensible_matching_rule: String::new(),
            condition: String::new(),
        }
    }

// Consumes the next rune (or operator) at the front of `remaining`, returns the number of bytes consumed.
    pub(super) fn step(&mut self, remaining: &str, current: char, width: usize) -> usize {
        match self.state {
            ReadState::Attr => self.step_attr(remaining, current, width),
            ReadState::ExtensibleMatchingRule if remaining.starts_with(":=") => {
                self.state = ReadState::Condition;
                2
            }
            ReadState::ExtensibleMatchingRule => {
                self.extensible_matching_rule.push(current);
                width
            }
            ReadState::Condition => {
                self.condition.push(current);
                width
            }
        }
    }

fn step_attr(&mut self, remaining: &str, current: char, width: usize) -> usize {
        let Some((op, tag, dn, next)) = ATTR_OPERATORS.iter().find(|operator| remaining.starts_with(operator.0)).copied() else {
            self.attribute.push(current);
            return width;
        };
        self.packet = Some(Pkt::ctx(tag));
        self.extensible_dn_attributes |= dn;
        self.state = next;
        op.len()
    }

// The BER of the filter.
    pub(super) fn encode(mut self) -> Result<Vec<u8>> {
        let Some(mut packet) = self.packet.take() else {
            return Err(filter_err("ldap: error parsing filter"));
        };
        if packet.id == (0xa0 | FILTER_EXTENSIBLE_MATCH) {
            return self.encode_extensible(packet);
        }
        if packet.id == (0xa0 | FILTER_EQUALITY_MATCH) && self.condition == "*" {
            return Ok(enc_octets(0x80 | FILTER_PRESENT, self.attribute.as_bytes()));
        }
        if packet.id == (0xa0 | FILTER_EQUALITY_MATCH) && self.condition.contains('*') {
            packet.kids.push(enc_octets(TAG_OCTET_STRING, self.attribute.as_bytes()));
            packet.id = 0xa0 | FILTER_SUBSTRINGS;
            packet.kids.push(tlv(TAG_SEQUENCE, &concat(&substring_parts(&self.condition)?)));
            return Ok(packet.encode());
        }
        let encoded = decode_escaped_symbols(&self.condition)?;
        packet.kids.push(enc_octets(TAG_OCTET_STRING, self.attribute.as_bytes()));
        packet.kids.push(enc_octets(TAG_OCTET_STRING, &encoded));
        Ok(packet.encode())
    }

// MatchingRuleAssertion
    fn encode_extensible(&self, mut packet: Pkt) -> Result<Vec<u8>> {
        if !self.extensible_matching_rule.is_empty() {
            packet.kids.push(enc_octets(0x81, self.extensible_matching_rule.as_bytes()));
        }
        if !self.attribute.is_empty() {
            packet.kids.push(enc_octets(0x82, self.attribute.as_bytes()));
        }
        let encoded = decode_escaped_symbols(&self.condition)?;
        packet.kids.push(enc_octets(0x83, &encoded));
        if self.extensible_dn_attributes {
            packet.kids.push(tlv(0x84, &[0xff]));
        }
        Ok(packet.encode())
    }
}
