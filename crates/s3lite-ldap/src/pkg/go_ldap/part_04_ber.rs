//! Minimal BER encoder / decoder and RFC 4515 filter compiler for the LDAP client (`Conn`).
//! Only the subset of ASN.1 BER needed by LDAPv3 (definite lengths, single-byte tags) is implemented.
use anyhow::{anyhow, Result};
use super::*;

pub(super) const TAG_BOOLEAN: u8 = 0x01;
pub(super) const TAG_INTEGER: u8 = 0x02;
pub(super) const TAG_OCTET_STRING: u8 = 0x04;
pub(super) const TAG_ENUMERATED: u8 = 0x0a;
pub(super) const TAG_SEQUENCE: u8 = 0x30;
#[cfg(test)]
pub(super) const TAG_SET: u8 = 0x31;

pub(super) fn encLen(out: &mut Vec<u8>, n: usize) {
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let b = (n as u64).to_be_bytes();
        let skip = b.iter().take_while(|x| **x == 0).count();
        out.push(0x80 | (8 - skip) as u8);
        out.extend_from_slice(&b[skip..]);
    }
}

/// tlv - tag + length + contents.
pub(super) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    encLen(&mut out, content.len());
    out.extend_from_slice(content);
    out
}

pub(super) fn encInt(tag: u8, v: i64) -> Vec<u8> {
    let b = v.to_be_bytes();
    let mut start = 0;
    while start < 7 && ((b[start] == 0 && b[start + 1] & 0x80 == 0) || (b[start] == 0xff && b[start + 1] & 0x80 != 0)) {
        start += 1;
    }
    tlv(tag, &b[start..])
}

pub(super) fn encBool(v: bool) -> Vec<u8> {
    tlv(TAG_BOOLEAN, &[if v { 0xff } else { 0x00 }])
}

pub(super) fn encOctets(tag: u8, v: &[u8]) -> Vec<u8> {
    tlv(tag, v)
}

pub(super) fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// A decoded BER element (borrowing its contents from the input buffer).
#[derive(Clone, Copy, Debug)]
pub(super) struct Elem<'a> {
    pub tag: u8,
    pub content: &'a [u8],
}

impl<'a> Elem<'a> {
    /// Splits the contents into child elements.
    pub fn children(&self) -> Result<Vec<Elem<'a>>> {
        let mut rest = self.content;
        let mut out = Vec::new();
        while !rest.is_empty() {
            let (e, r) = decodeElem(rest)?;
            out.push(e);
            rest = r;
        }
        Ok(out)
    }
    pub fn int(&self) -> Result<i64> {
        if self.content.is_empty() || self.content.len() > 8 {
            return Err(anyhow!("ber: bad integer length {}", self.content.len()));
        }
        let mut v: i64 = if self.content[0] & 0x80 != 0 { -1 } else { 0 };
        for b in self.content {
            v = (v << 8) | *b as i64;
        }
        Ok(v)
    }
    pub fn string(&self) -> String {
        String::from_utf8_lossy(self.content).into_owned()
    }
}

/// decodeElem - decodes one element from the front of `buf`, returns it and the remaining bytes.
pub(super) fn decodeElem(buf: &[u8]) -> Result<(Elem<'_>, &[u8])> {
    if buf.len() < 2 {
        return Err(anyhow!("ber: short buffer"));
    }
    let tag = buf[0];
    if tag & 0x1f == 0x1f {
        return Err(anyhow!("ber: multi-byte tags are not supported"));
    }
    let (len, hdr) = if buf[1] & 0x80 == 0 {
        (buf[1] as usize, 2usize)
    } else {
        let n = (buf[1] & 0x7f) as usize;
        if n == 0 || n > 4 || buf.len() < 2 + n {
            return Err(anyhow!("ber: unsupported length encoding"));
        }
        let mut l = 0usize;
        for b in &buf[2..2 + n] {
            l = (l << 8) | *b as usize;
        }
        (l, 2 + n)
    };
    if buf.len() < hdr + len {
        return Err(anyhow!("ber: truncated element"));
    }
    Ok((Elem { tag, content: &buf[hdr..hdr + len] }, &buf[hdr + len..]))
}

// ------------------------------------------------------------------------------------------------
// Filter compiler (RFC 4515 string representation -> RFC 4511 Filter)
// ------------------------------------------------------------------------------------------------

/// CompileFilter - compiles an LDAP string filter into its BER encoding (go-ldap v3.4.15 filter.go).
pub fn CompileFilter(filter: &str) -> Result<Vec<u8>> {
    if filter.is_empty() || filter.as_bytes()[0] != b'(' {
        return Err(NewError(ErrorFilterCompile, "ldap: filter does not start with an '('"));
    }
    let (packet, pos) = compileFilter(filter, 1)?;
    if pos < filter.len() {
        // Go: filter[pos:] is a byte slice of the string
        return Err(NewError(ErrorFilterCompile, format!("ldap: finished compiling filter with extra at end: {}", String::from_utf8_lossy(&filter.as_bytes()[pos..]))));
    }
    Ok(packet)
}

fn filterErr(msg: impl std::fmt::Display) -> anyhow::Error {
    NewError(ErrorFilterCompile, msg)
}

const FilterAnd: u8 = 0;
const FilterOr: u8 = 1;
const FilterNot: u8 = 2;
const FilterEqualityMatch: u8 = 3;
const FilterSubstrings: u8 = 4;
const FilterGreaterOrEqual: u8 = 5;
const FilterLessOrEqual: u8 = 6;
const FilterPresent: u8 = 7;
const FilterApproxMatch: u8 = 8;
const FilterExtensibleMatch: u8 = 9;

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
fn decodeRune(s: &str, pos: usize) -> (char, usize) {
    s.get(pos..)
        .and_then(|r| r.chars().next())
        .map_or(('\u{fffd}', 0), |c| (c, c.len_utf8()))
}

// closeParen - the position after the ')' expected at `pos`.
fn closeParen(filter: &str, pos: usize) -> Result<usize> {
    let b = filter.as_bytes();
    if pos >= b.len() {
        return Err(filterErr("ldap: unexpected end of filter"));
    }
    if b[pos] != b')' {
        return Err(filterErr(format!("ldap: expected ')' at position {}", pos)));
    }
    Ok(pos + 1)
}

fn compileFilterSet(filter: &str, mut pos: usize, parent: &mut Pkt) -> Result<usize> {
    let b = filter.as_bytes();
    while pos < b.len() && b[pos] == b'(' {
        let (child, newPos) = compileFilter(filter, pos + 1)?;
        pos = newPos;
        parent.kids.push(child);
    }
    closeParen(filter, pos)
}

// compileFilter returns the encoded element and the position after it (`pos` never points past the end: every
// caller advances by the width of a rune it has just read).
fn compileFilter(filter: &str, pos: usize) -> Result<(Vec<u8>, usize)> {
    let (cur, width) = decodeRune(filter, pos);
    match cur {
        '\u{fffd}' => Err(filterErr(format!("ldap: error reading rune at position {}", pos))),
        '(' => {
            let (packet, np) = compileFilter(filter, pos + width)?;
            Ok((packet, closeParen(filter, np)?))
        }
        '&' | '|' => {
            let mut packet = Pkt::ctx(if cur == '&' { FilterAnd } else { FilterOr });
            let np = compileFilterSet(filter, pos + width, &mut packet)?;
            Ok((packet.encode(), np))
        }
        '!' => {
            let mut packet = Pkt::ctx(FilterNot);
            let (child, np) = compileFilter(filter, pos + width)?;
            packet.kids.push(child);
            Ok((packet.encode(), np))
        }
        _ => compileSimpleFilter(filter, pos),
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
    (":dn:=", FilterExtensibleMatch, true, ReadState::Condition),
    (":dn:", FilterExtensibleMatch, true, ReadState::ExtensibleMatchingRule),
    (":=", FilterExtensibleMatch, false, ReadState::Condition),
    (":", FilterExtensibleMatch, false, ReadState::ExtensibleMatchingRule),
    ("=", FilterEqualityMatch, false, ReadState::Condition),
    (">=", FilterGreaterOrEqual, false, ReadState::Condition),
    ("<=", FilterLessOrEqual, false, ReadState::Condition),
    ("~=", FilterApproxMatch, false, ReadState::Condition),
];

// The parts of a simple filter ("attr=value", "attr:dn:rule:=value", ...) as scanned from the string.
struct SimpleFilter {
    state: ReadState,
    packet: Option<Pkt>,
    attribute: String,
    extensibleDNAttributes: bool,
    extensibleMatchingRule: String,
    condition: String,
}

impl SimpleFilter {
    fn new() -> SimpleFilter {
        SimpleFilter {
            state: ReadState::Attr,
            packet: None,
            attribute: String::new(),
            extensibleDNAttributes: false,
            extensibleMatchingRule: String::new(),
            condition: String::new(),
        }
    }

    // Consumes the next rune (or operator) at the front of `remaining`, returns the number of bytes consumed.
    fn step(&mut self, remaining: &str, cur: char, width: usize) -> usize {
        match self.state {
            ReadState::Attr => self.stepAttr(remaining, cur, width),
            ReadState::ExtensibleMatchingRule if remaining.starts_with(":=") => {
                self.state = ReadState::Condition;
                2
            }
            ReadState::ExtensibleMatchingRule => {
                self.extensibleMatchingRule.push(cur);
                width
            }
            ReadState::Condition => {
                self.condition.push(cur);
                width
            }
        }
    }

    fn stepAttr(&mut self, remaining: &str, cur: char, width: usize) -> usize {
        let Some((op, tag, dn, next)) = ATTR_OPERATORS.iter().find(|o| remaining.starts_with(o.0)).copied() else {
            self.attribute.push(cur);
            return width;
        };
        self.packet = Some(Pkt::ctx(tag));
        self.extensibleDNAttributes |= dn;
        self.state = next;
        op.len()
    }

    // The BER of the filter.
    fn encode(mut self) -> Result<Vec<u8>> {
        let Some(mut packet) = self.packet.take() else {
            return Err(filterErr("ldap: error parsing filter"));
        };
        if packet.id == (0xa0 | FilterExtensibleMatch) {
            return self.encodeExtensible(packet);
        }
        if packet.id == (0xa0 | FilterEqualityMatch) && self.condition == "*" {
            return Ok(encOctets(0x80 | FilterPresent, self.attribute.as_bytes()));
        }
        if packet.id == (0xa0 | FilterEqualityMatch) && self.condition.contains('*') {
            packet.kids.push(encOctets(TAG_OCTET_STRING, self.attribute.as_bytes()));
            packet.id = 0xa0 | FilterSubstrings;
            packet.kids.push(tlv(TAG_SEQUENCE, &concat(&substringParts(&self.condition)?)));
            return Ok(packet.encode());
        }
        let encoded = decodeEscapedSymbols(&self.condition)?;
        packet.kids.push(encOctets(TAG_OCTET_STRING, self.attribute.as_bytes()));
        packet.kids.push(encOctets(TAG_OCTET_STRING, &encoded));
        Ok(packet.encode())
    }

    // MatchingRuleAssertion
    fn encodeExtensible(&self, mut packet: Pkt) -> Result<Vec<u8>> {
        if !self.extensibleMatchingRule.is_empty() {
            packet.kids.push(encOctets(0x81, self.extensibleMatchingRule.as_bytes()));
        }
        if !self.attribute.is_empty() {
            packet.kids.push(encOctets(0x82, self.attribute.as_bytes()));
        }
        let encoded = decodeEscapedSymbols(&self.condition)?;
        packet.kids.push(encOctets(0x83, &encoded));
        if self.extensibleDNAttributes {
            packet.kids.push(tlv(0x84, &[0xff]));
        }
        Ok(packet.encode())
    }
}

// The substring choices of "a*b*c": initial (0x80), any (0x81) and final (0x82); empty parts are skipped.
fn substringParts(condition: &str) -> Result<Vec<Vec<u8>>> {
    let parts: Vec<&str> = condition.split('*').collect();
    let last = parts.len() - 1;
    let tagOf = |i: usize| match i {
        0 => 0x80,
        i if i == last => 0x82,
        _ => 0x81,
    };
    let mut seq = Vec::new();
    for (i, part) in parts.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
        seq.push(encOctets(tagOf(i), &decodeEscapedSymbols(part)?));
    }
    Ok(seq)
}

// compileSimpleFilter - "attr op value" starting at `pos`, up to and including the closing ')'.
fn compileSimpleFilter(filter: &str, pos: usize) -> Result<(Vec<u8>, usize)> {
    let len = filter.len();
    let mut pos = pos;
    let mut simple = SimpleFilter::new();
    while pos < len {
        let (cur, width) = decodeRune(filter, pos);
        if cur == ')' {
            break;
        }
        if cur == '\u{fffd}' {
            return Err(filterErr(format!("ldap: error reading rune at position {}", pos)));
        }
        pos += simple.step(&filter[pos..], cur, width);
    }
    if pos == len {
        return Err(filterErr("ldap: unexpected end of filter"));
    }
    // `pos` is at the ')' that ended the loop (one byte wide)
    Ok((simple.encode()?, pos + 1))
}

// decodeEscapedSymbols: "\xx" hex escapes (go-ldap filter.go decodeEscapedSymbols). Everything else is copied bytewise.
fn decodeEscapedSymbols(src: &str) -> Result<Vec<u8>> {
    let b = src.as_bytes();
    let mut buffer: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] != b'\\' {
            buffer.push(b[i]);
            i += 1;
            continue;
        }
        // io.ReadFull(reader, byteHex[2]) reads BYTES
        let rest = &b[i + 1..];
        match rest.len() {
            0 => return Err(filterErr("ldap: invalid characters for escape in filter: EOF")),
            1 => return Err(filterErr("ldap: missing characters for escape in filter")),
            _ => buffer.push(hexPair(rest[0], rest[1])?),
        }
        i += 3;
    }
    Ok(buffer)
}

// hexPair - the byte of two hex digits, or the hex.InvalidByteError text of the first bad one.
fn hexPair(h: u8, l: u8) -> Result<u8> {
    match (hexval(h), hexval(l)) {
        (Some(a), Some(b)) => Ok(a << 4 | b),
        (a, _) => {
            let bad = if a.is_none() { h } else { l };
            let shown = if (0x20..0x7f).contains(&bad) { format!("U+{:04X} '{}'", bad, bad as char) } else { format!("U+{:04X}", bad) };
            Err(filterErr(format!("ldap: invalid characters for escape in filter: encoding/hex: invalid byte: {}", shown)))
        }
    }
}

#[cfg(test)]
#[path = "part_04_ber_tests.rs"]
mod tests;
