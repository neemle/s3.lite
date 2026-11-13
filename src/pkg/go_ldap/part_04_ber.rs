//! Minimal BER encoder / decoder and RFC 4515 filter compiler for the LDAP client (`Conn`).
//! Only the subset of ASN.1 BER needed by LDAPv3 (definite lengths, single-byte tags) is implemented.
use anyhow::{anyhow, Result};
use super::*;

pub(super) const TAG_BOOLEAN: u8 = 0x01;
pub(super) const TAG_INTEGER: u8 = 0x02;
pub(super) const TAG_OCTET_STRING: u8 = 0x04;
pub(super) const TAG_ENUMERATED: u8 = 0x0a;
pub(super) const TAG_SEQUENCE: u8 = 0x30;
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

/// CompileFilter - compiles an LDAP string filter into its BER encoding.
pub fn CompileFilter(filter: &str) -> Result<Vec<u8>> {
    let b = filter.as_bytes();
    if b.is_empty() || b[0] != b'(' {
        return Err(NewError(ErrorFilterCompile, "ldap: filter does not start with an '('"));
    }
    let (out, pos) = compileFilter(b, 1)?;
    if pos != b.len() {
        return Err(NewError(ErrorFilterCompile, "ldap: finished compiling filter with extra at end"));
    }
    Ok(out)
}

fn filterErr(msg: &str) -> anyhow::Error {
    NewError(ErrorFilterCompile, msg)
}

// Parses after a '(' up to and including the matching ')'.
fn compileFilter(b: &[u8], mut pos: usize) -> Result<(Vec<u8>, usize)> {
    if pos >= b.len() {
        return Err(filterErr("ldap: unexpected end of filter"));
    }
    match b[pos] {
        c @ (b'&' | b'|') => {
            pos += 1;
            let mut kids = Vec::new();
            while pos < b.len() && b[pos] == b'(' {
                let (k, p) = compileFilter(b, pos + 1)?;
                kids.push(k);
                pos = p;
            }
            if pos >= b.len() || b[pos] != b')' {
                return Err(filterErr("ldap: unexpected end of filter, expected ')'"));
            }
            Ok((tlv(if c == b'&' { 0xa0 } else { 0xa1 }, &concat(&kids)), pos + 1))
        }
        b'!' => {
            pos += 1;
            if pos >= b.len() || b[pos] != b'(' {
                return Err(filterErr("ldap: '!' must be followed by a filter"));
            }
            let (k, p) = compileFilter(b, pos + 1)?;
            if p >= b.len() || b[p] != b')' {
                return Err(filterErr("ldap: unexpected end of filter, expected ')'"));
            }
            Ok((tlv(0xa2, &k), p + 1))
        }
        _ => {
            let end = findItemEnd(b, pos)?;
            let out = compileItem(&b[pos..end])?;
            Ok((out, end + 1))
        }
    }
}

// Finds the ')' closing the item starting at pos (a literal ')' is always escaped as \29).
fn findItemEnd(b: &[u8], pos: usize) -> Result<usize> {
    let mut i = pos;
    while i < b.len() {
        match b[i] {
            b')' => return Ok(i),
            b'(' => return Err(filterErr("ldap: unexpected '(' in filter item")),
            _ => i += 1,
        }
    }
    Err(filterErr("ldap: unexpected end of filter, expected ')'"))
}

// unescapeValue - decodes \xx hex escapes of an assertion value.
fn unescapeValue(v: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(v.len());
    let mut i = 0;
    while i < v.len() {
        if v[i] == b'\\' {
            let h = v
                .get(i + 1..i + 3)
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| u8::from_str_radix(s, 16).ok());
            match h {
                Some(x) => out.push(x),
                None => return Err(filterErr("ldap: invalid escape in filter value")),
            }
            i += 3;
        } else {
            out.push(v[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn compileItem(item: &[u8]) -> Result<Vec<u8>> {
    let eq = item.iter().position(|c| *c == b'=').ok_or_else(|| filterErr("ldap: missing '=' in filter item"))?;
    let (mut attr, value) = (&item[..eq], &item[eq + 1..]);
    let mut kind = 0xa3u8; // equalityMatch
    match attr.last().copied() {
        Some(b'~') => {
            kind = 0xa8; // approxMatch
            attr = &attr[..attr.len() - 1];
        }
        Some(b'>') => {
            kind = 0xa5; // greaterOrEqual
            attr = &attr[..attr.len() - 1];
        }
        Some(b'<') => {
            kind = 0xa6; // lessOrEqual
            attr = &attr[..attr.len() - 1];
        }
        Some(b':') => return compileExtensible(attr, value),
        _ => {}
    }
    if attr.is_empty() {
        return Err(filterErr("ldap: empty attribute description in filter"));
    }
    if kind == 0xa3 {
        if value == b"*" {
            return Ok(encOctets(0x87, attr)); // present
        }
        if value.contains(&b'*') {
            return compileSubstrings(attr, value);
        }
    }
    let v = unescapeValue(value)?;
    Ok(tlv(kind, &concat(&[encOctets(TAG_OCTET_STRING, attr), encOctets(TAG_OCTET_STRING, &v)])))
}

fn compileSubstrings(attr: &[u8], value: &[u8]) -> Result<Vec<u8>> {
    let parts: Vec<&[u8]> = value.split(|c| *c == b'*').collect();
    let mut subs: Vec<Vec<u8>> = Vec::new();
    let last = parts.len() - 1;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        let tag = if i == 0 {
            0x80 // initial
        } else if i == last {
            0x82 // final
        } else {
            0x81 // any
        };
        subs.push(encOctets(tag, &unescapeValue(p)?));
    }
    Ok(tlv(0xa4, &concat(&[encOctets(TAG_OCTET_STRING, attr), tlv(TAG_SEQUENCE, &concat(&subs))])))
}

// attr:dn:rule:=value  (attr and rule optional); `lhs` still carries the trailing ':' of ":=".
fn compileExtensible(lhs: &[u8], value: &[u8]) -> Result<Vec<u8>> {
    let s = String::from_utf8_lossy(&lhs[..lhs.len() - 1]).into_owned();
    let mut attr = String::new();
    let mut rule = String::new();
    let mut dn = false;
    for (i, p) in s.split(':').enumerate() {
        if p.eq_ignore_ascii_case("dn") {
            dn = true;
        } else if i == 0 {
            attr = p.to_string();
        } else if !p.is_empty() {
            rule = p.to_string();
        }
    }
    if attr.is_empty() && rule.is_empty() {
        return Err(filterErr("ldap: extensible match needs an attribute or a matching rule"));
    }
    let mut kids = Vec::new();
    if !rule.is_empty() {
        kids.push(encOctets(0x81, rule.as_bytes()));
    }
    if !attr.is_empty() {
        kids.push(encOctets(0x82, attr.as_bytes()));
    }
    kids.push(encOctets(0x83, &unescapeValue(value)?));
    if dn {
        kids.push(tlv(0x84, &[0xff]));
    }
    Ok(tlv(0xa9, &concat(&kids)))
}
