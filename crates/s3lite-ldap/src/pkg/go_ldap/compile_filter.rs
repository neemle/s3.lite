use std::fmt;
use anyhow::{Result, anyhow};
use std::sync::Arc;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use crate::pkg::go_ldap::constants_application::{FILTER_AND, FILTER_NOT, FILTER_OR};
use crate::pkg::go_ldap::error_fold::hexval;
use crate::pkg::go_ldap::decode_enc::{close_paren, decode_rune, enc_octets, filter_err};
use crate::pkg::go_ldap::pkt::Pkt;
use crate::pkg::go_ldap::simple_filter::SimpleFilter;

fn compile_filter_set(filter: &str, mut pos: usize, parent: &mut Pkt) -> Result<usize> {
    let bytes = filter.as_bytes();
    while pos < bytes.len() && bytes[pos] == b'(' {
        let (child, new_pos) = compile_filter_expression(filter, pos + 1)?;
        pos = new_pos;
        parent.kids.push(child);
    }
    close_paren(filter, pos)
}

// compileFilter returns the encoded element and the position after it (`pos` never points past the end: every
// caller advances by the width of a rune it has just read).
pub(super) fn compile_filter_expression(filter: &str, pos: usize) -> Result<(Vec<u8>, usize)> {
    let (current, width) = decode_rune(filter, pos);
    match current {
        '\u{fffd}' => Err(filter_err(format!("ldap: error reading rune at position {}", pos))),
        '(' => {
            let (packet, np) = compile_filter_expression(filter, pos + width)?;
            Ok((packet, close_paren(filter, np)?))
        }
        '&' | '|' => {
            let mut packet = Pkt::ctx(if current == '&' { FILTER_AND } else { FILTER_OR });
            let np = compile_filter_set(filter, pos + width, &mut packet)?;
            Ok((packet.encode(), np))
        }
        '!' => {
            let mut packet = Pkt::ctx(FILTER_NOT);
            let (child, np) = compile_filter_expression(filter, pos + width)?;
            packet.kids.push(child);
            Ok((packet.encode(), np))
        }
        _ => compile_simple_filter(filter, pos),
    }
}

// The substring choices of "a*b*c": initial (0x80), any (0x81) and final (0x82); empty parts are skipped.
pub(super) fn substring_parts(condition: &str) -> Result<Vec<Vec<u8>>> {
    let parts: Vec<&str> = condition.split('*').collect();
    let last = parts.len() - 1;
    let tag_of = |i: usize| match i {
        0 => 0x80,
        i if i == last => 0x82,
        _ => 0x81,
    };
    let mut seq = Vec::new();
    for (i, part) in parts.iter().enumerate().filter(|(_, part)| !part.is_empty()) {
        seq.push(enc_octets(tag_of(i), &decode_escaped_symbols(part)?));
    }
    Ok(seq)
}

// compileSimpleFilter - "attr op value" starting at `pos`, up to and including the closing ')'.
fn compile_simple_filter(filter: &str, pos: usize) -> Result<(Vec<u8>, usize)> {
    let len = filter.len();
    let mut pos = pos;
    let mut simple = SimpleFilter::new();
    while pos < len {
        let (current, width) = decode_rune(filter, pos);
        if current == ')' {
            break;
        }
        if current == '\u{fffd}' {
            return Err(filter_err(format!("ldap: error reading rune at position {}", pos)));
        }
        pos += simple.step(&filter[pos..], current, width);
    }
    if pos == len {
        return Err(filter_err("ldap: unexpected end of filter"));
    }
    // `pos` is at the ')' that ended the loop (one byte wide)
    Ok((simple.encode()?, pos + 1))
}

// decodeEscapedSymbols: "\xx" hex escapes (go-ldap filter.go decodeEscapedSymbols). Everything else is copied bytewise.
pub(super) fn decode_escaped_symbols(source: &str) -> Result<Vec<u8>> {
    let bytes = source.as_bytes();
    let mut buffer: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'\\' {
            buffer.push(bytes[i]);
            i += 1;
            continue;
        }
        // io.ReadFull(reader, byteHex[2]) reads BYTES
        let rest = &bytes[i + 1..];
        match rest.len() {
            0 => return Err(filter_err("ldap: invalid characters for escape in filter: EOF")),
            1 => return Err(filter_err("ldap: missing characters for escape in filter")),
            _ => buffer.push(hex_pair(rest[0], rest[1])?),
        }
        i += 3;
    }
    Ok(buffer)
}

// hexPair - the byte of two hex digits, or the hex.InvalidByteError text of the first bad one.
pub(crate) fn hex_pair(high_char: u8, low_char: u8) -> Result<u8> {
    match (hexval(high_char), hexval(low_char)) {
        (Some(high), Some(low)) => Ok(high << 4 | low),
        (high, _) => {
            let bad = if high.is_none() { high_char } else { low_char };
            let shown = if (0x20..0x7f).contains(&bad) { format!("U+{:04X} '{}'", bad, bad as char) } else { format!("U+{:04X}", bad) };
            Err(filter_err(format!("ldap: invalid characters for escape in filter: encoding/hex: invalid byte: {}", shown)))
        }
    }
}
