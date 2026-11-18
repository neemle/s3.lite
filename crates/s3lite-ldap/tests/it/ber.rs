//! A tiny BER codec for the fake LDAP server and the tests. It is written independently of the crate's own
//! encoder so that the tests really check the bytes the client puts on the wire (RFC 4511, definite lengths only).
use std::io::{self, Read};

pub fn len_bytes(n: usize) -> Vec<u8> {
    if n < 0x80 {
        return vec![n as u8];
    }
    let b = (n as u64).to_be_bytes();
    let skip = b.iter().take_while(|x| **x == 0).count();
    let mut out = vec![0x80 | (8 - skip) as u8];
    out.extend_from_slice(&b[skip..]);
    out
}

pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(len_bytes(content.len()));
    out.extend_from_slice(content);
    out
}

pub fn int(tag: u8, v: i64) -> Vec<u8> {
    let b = v.to_be_bytes();
    let mut start = 0;
    while start < 7 && ((b[start] == 0 && b[start + 1] & 0x80 == 0) || (b[start] == 0xff && b[start + 1] & 0x80 != 0)) {
        start += 1;
    }
    tlv(tag, &b[start..])
}

pub fn oct(tag: u8, bytes: &[u8]) -> Vec<u8> {
    tlv(tag, bytes)
}

pub fn boolean(v: bool) -> Vec<u8> {
    tlv(0x01, &[if v { 0xff } else { 0 }])
}

pub fn cat(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

pub fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &cat(parts))
}

/// One decoded element: identifier octet and contents.
#[derive(Clone, Debug)]
pub struct El {
    pub tag: u8,
    pub content: Vec<u8>,
}

impl El {
    pub fn kids(&self) -> Vec<El> {
        let mut rest = &self.content[..];
        let mut out = Vec::new();
        while !rest.is_empty() {
            let (e, n) = parse(rest).expect("well-formed child element");
            out.push(e);
            rest = &rest[n..];
        }
        out
    }
    pub fn int(&self) -> i64 {
        let mut v: i64 = if self.content.first().is_some_and(|b| b & 0x80 != 0) { -1 } else { 0 };
        for b in &self.content {
            v = (v << 8) | *b as i64;
        }
        v
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.content).into_owned()
    }
}

/// Parses one element from the front of `buf`; returns it and the number of bytes consumed.
pub fn parse(buffer: &[u8]) -> Option<(El, usize)> {
    let tag = *buffer.first()?;
    let l0 = *buffer.get(1)? as usize;
    let (len, hdr) = if l0 & 0x80 == 0 {
        (l0, 2)
    } else {
        let n = l0 & 0x7f;
        let lb = buffer.get(2..2 + n)?;
        (lb.iter().fold(0usize, |a, b| (a << 8) | *b as usize), 2 + n)
    };
    let content = buffer.get(hdr..hdr + len)?.to_vec();
    Some((El { tag, content }, hdr + len))
}

/// Reads one complete TLV from a stream (the raw bytes, header included).
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut raw = vec![0u8; 2];
    reader.read_exact(&mut raw)?;
    let len = if raw[1] & 0x80 == 0 {
        raw[1] as usize
    } else {
        let n = (raw[1] & 0x7f) as usize;
        let mut lb = vec![0u8; n];
        reader.read_exact(&mut lb)?;
        raw.extend_from_slice(&lb);
        lb.iter().fold(0usize, |a, b| (a << 8) | *b as usize)
    };
    let at = raw.len();
    raw.resize(at + len, 0);
    reader.read_exact(&mut raw[at..])?;
    Ok(raw)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{:02x}", x)).collect()
}
