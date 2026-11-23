use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::read_state::ReadState;

pub(super) const APPLICATION_EXTENDED_RESPONSE: u8 = 0x78;

pub(super) const TAG_BOOLEAN: u8 = 0x01;

pub(super) const TAG_INTEGER: u8 = 0x02;

pub(super) const TAG_OCTET_STRING: u8 = 0x04;

pub(super) const TAG_ENUMERATED: u8 = 0x0a;

pub(super) const TAG_SEQUENCE: u8 = 0x30;

#[cfg(test)]
pub(super) const TAG_SET: u8 = 0x31;

pub(super) const FILTER_AND: u8 = 0;

pub(super) const FILTER_OR: u8 = 1;

pub(super) const FILTER_NOT: u8 = 2;

pub(super) const FILTER_EQUALITY_MATCH: u8 = 3;

pub(super) const FILTER_SUBSTRINGS: u8 = 4;

const FILTER_GREATER_OR_EQUAL: u8 = 5;

const FILTER_LESS_OR_EQUAL: u8 = 6;

pub(super) const FILTER_PRESENT: u8 = 7;

const FILTER_APPROX_MATCH: u8 = 8;

pub(super) const FILTER_EXTENSIBLE_MATCH: u8 = 9;

// The operators that end the attribute of a simple filter: (text, filter tag, "dn" flag, next state).
pub(super) const ATTR_OPERATORS: [(&str, u8, bool, ReadState); 8] = [
    (":dn:=", FILTER_EXTENSIBLE_MATCH, true, ReadState::Condition),
    (":dn:", FILTER_EXTENSIBLE_MATCH, true, ReadState::ExtensibleMatchingRule),
    (":=", FILTER_EXTENSIBLE_MATCH, false, ReadState::Condition),
    (":", FILTER_EXTENSIBLE_MATCH, false, ReadState::ExtensibleMatchingRule),
    ("=", FILTER_EQUALITY_MATCH, false, ReadState::Condition),
    (">=", FILTER_GREATER_OR_EQUAL, false, ReadState::Condition),
    ("<=", FILTER_LESS_OR_EQUAL, false, ReadState::Condition),
    ("~=", FILTER_APPROX_MATCH, false, ReadState::Condition),
];
