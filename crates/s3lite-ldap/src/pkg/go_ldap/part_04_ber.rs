//! Minimal BER encoder / decoder and RFC 4515 filter compiler for the LDAP client (`Conn`).
//! Only the subset of ASN.1 BER needed by LDAPv3 (definite lengths, single-byte tags) is implemented.
use anyhow::{anyhow, Result};
use crate::pkg::go_ldap::part_01_scope_base_object::{ERROR_FILTER_COMPILE, new_error};
use crate::pkg::go_ldap::part_02_encode_string::hexval;

pub(super) const TAG_BOOLEAN: u8 = 0x01;
pub(super) const TAG_INTEGER: u8 = 0x02;
pub(super) const TAG_OCTET_STRING: u8 = 0x04;
pub(super) const TAG_ENUMERATED: u8 = 0x0a;
pub(super) const TAG_SEQUENCE: u8 = 0x30;
#[cfg(test)]
pub(super) const TAG_SET: u8 = 0x31;

pub(super) fn enc_len(out: &mut Vec<u8>, n: usize) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let bytes = (n as u64).to_be_bytes();
        let skip = bytes.iter().take_while(|x| **x == 0).count();
        out.push(0x80 | (8 - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
}

/// tlv - tag + length + contents.
pub(super) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    enc_len(&mut out, content.len());
    out.extend_from_slice(content);
    out
}

pub(super) fn enc_int(tag: u8, value: i64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut start = 0;
    while start < 7 && ((bytes[start] == 0 && bytes[start + 1] & 0x80 == 0) || (bytes[start] == 0xff && bytes[start + 1] & 0x80 != 0)) {
        start += 1;
    }
    tlv(tag, &bytes[start..])
}

pub(super) fn enc_bool(value: bool) -> Vec<u8> {
    tlv(TAG_BOOLEAN, &[if value { 0xff } else { 0x00 }])
}

pub(super) fn enc_octets(tag: u8, content: &[u8]) -> Vec<u8> {
    tlv(tag, content)
}

pub(super) fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied()).collect()
}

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

/// decodeElem - decodes one element from the front of `buf`, returns it and the remaining bytes.
pub(super) fn decode_elem(buffer: &[u8]) -> Result<(Elem<'_>, &[u8])> {
    if buffer.len() < 2 {
        return Err(anyhow!("ber: short buffer"));
    }
    let tag = buffer[0];
    if tag & 0x1f == 0x1f {
        return Err(anyhow!("ber: multi-byte tags are not supported"));
    }
    let (len, hdr) = if buffer[1] & 0x80 == 0 {
        (buffer[1] as usize, 2usize)
    } else {
        let n = (buffer[1] & 0x7f) as usize;
        if n == 0 || n > 4 || buffer.len() < 2 + n {
            return Err(anyhow!("ber: unsupported length encoding"));
        }
        let mut length = 0usize;
        for byte in &buffer[2..2 + n] {
            length = (length << 8) | *byte as usize;
        }
        (length, 2 + n)
    };
    if buffer.len() < hdr + len {
        return Err(anyhow!("ber: truncated element"));
    }
    Ok((Elem { tag, content: &buffer[hdr..hdr + len] }, &buffer[hdr + len..]))
}

// ------------------------------------------------------------------------------------------------
// Filter compiler (RFC 4515 string representation -> RFC 4511 Filter)
// ------------------------------------------------------------------------------------------------

/// CompileFilter - compiles an LDAP string filter into its BER encoding (go-ldap v3.4.15 filter.go).
pub fn compile_filter(filter: &str) -> Result<Vec<u8>> {
    if filter.is_empty() || filter.as_bytes()[0] != b'(' {
        return Err(new_error(ERROR_FILTER_COMPILE, "ldap: filter does not start with an '('"));
    }
    let (packet, pos) = compile_filter_expression(filter, 1)?;
    if pos < filter.len() {
        // Go: filter[pos:] is a byte slice of the string
        return Err(new_error(ERROR_FILTER_COMPILE, format!("ldap: finished compiling filter with extra at end: {}", String::from_utf8_lossy(&filter.as_bytes()[pos..]))));
    }
    Ok(packet)
}

fn filter_err(message: impl std::fmt::Display) -> anyhow::Error {
    new_error(ERROR_FILTER_COMPILE, message)
}

const FILTER_AND: u8 = 0;
const FILTER_OR: u8 = 1;
const FILTER_NOT: u8 = 2;
const FILTER_EQUALITY_MATCH: u8 = 3;
const FILTER_SUBSTRINGS: u8 = 4;
const FILTER_GREATER_OR_EQUAL: u8 = 5;
const FILTER_LESS_OR_EQUAL: u8 = 6;
const FILTER_PRESENT: u8 = 7;
const FILTER_APPROX_MATCH: u8 = 8;
const FILTER_EXTENSIBLE_MATCH: u8 = 9;

// A constructed BER element under construction: identifier octet and children.
#[derive(Clone)]
struct Pkt {
    id: u8,
    kids: Vec<Vec<u8>>,
}

impl Pkt {
    fn ctx(tag: u8) -> Pkt {
        Pkt { id: 0xa0 | tag, kids: Vec::new() }
    }
    fn encode(&self) -> Vec<u8> {
        tlv(self.id, &concat(&self.kids))
    }
}

// DecodeRuneInString: (RuneError, 0) at the end of the string.
fn decode_rune(text: &str, pos: usize) -> (char, usize) {
    text.get(pos..)
        .and_then(|text| text.chars().next())
        .map_or(('\u{fffd}', 0), |character| (character, character.len_utf8()))
}

// closeParen - the position after the ')' expected at `pos`.
fn close_paren(filter: &str, pos: usize) -> Result<usize> {
    let bytes = filter.as_bytes();
    if pos >= bytes.len() {
        return Err(filter_err("ldap: unexpected end of filter"));
    }
    if bytes[pos] != b')' {
        return Err(filter_err(format!("ldap: expected ')' at position {}", pos)));
    }
    Ok(pos + 1)
}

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
fn compile_filter_expression(filter: &str, pos: usize) -> Result<(Vec<u8>, usize)> {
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

#[derive(Clone, Copy, PartialEq)]
enum ReadState {
    Attr,
    ExtensibleMatchingRule,
    Condition,
}

// The operators that end the attribute of a simple filter: (text, filter tag, "dn" flag, next state).
const ATTR_OPERATORS: [(&str, u8, bool, ReadState); 8] = [
    (":dn:=", FILTER_EXTENSIBLE_MATCH, true, ReadState::Condition),
    (":dn:", FILTER_EXTENSIBLE_MATCH, true, ReadState::ExtensibleMatchingRule),
    (":=", FILTER_EXTENSIBLE_MATCH, false, ReadState::Condition),
    (":", FILTER_EXTENSIBLE_MATCH, false, ReadState::ExtensibleMatchingRule),
    ("=", FILTER_EQUALITY_MATCH, false, ReadState::Condition),
    (">=", FILTER_GREATER_OR_EQUAL, false, ReadState::Condition),
    ("<=", FILTER_LESS_OR_EQUAL, false, ReadState::Condition),
    ("~=", FILTER_APPROX_MATCH, false, ReadState::Condition),
];

// The parts of a simple filter ("attr=value", "attr:dn:rule:=value", ...) as scanned from the string.
struct SimpleFilter {
    state: ReadState,
    packet: Option<Pkt>,
    attribute: String,
    extensible_dn_attributes: bool,
    extensible_matching_rule: String,
    condition: String,
}

impl SimpleFilter {
    fn new() -> SimpleFilter {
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
    fn step(&mut self, remaining: &str, current: char, width: usize) -> usize {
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
    fn encode(mut self) -> Result<Vec<u8>> {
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

// The substring choices of "a*b*c": initial (0x80), any (0x81) and final (0x82); empty parts are skipped.
fn substring_parts(condition: &str) -> Result<Vec<Vec<u8>>> {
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
fn decode_escaped_symbols(source: &str) -> Result<Vec<u8>> {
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
fn hex_pair(high_char: u8, low_char: u8) -> Result<u8> {
    match (hexval(high_char), hexval(low_char)) {
        (Some(high), Some(low)) => Ok(high << 4 | low),
        (high, _) => {
            let bad = if high.is_none() { high_char } else { low_char };
            let shown = if (0x20..0x7f).contains(&bad) { format!("U+{:04X} '{}'", bad, bad as char) } else { format!("U+{:04X}", bad) };
            Err(filter_err(format!("ldap: invalid characters for escape in filter: encoding/hex: invalid byte: {}", shown)))
        }
    }
}

#[cfg(test)]
#[path = "part_04_ber_tests.rs"]
mod tests;
