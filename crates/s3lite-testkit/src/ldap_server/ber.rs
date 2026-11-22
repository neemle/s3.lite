//! A tiny BER codec for the fake LDAP server and the tests. It is written independently of the crate's own
//! encoder so that the tests really check the bytes the client puts on the wire (RFC 4511, definite lengths only).
use std::io::{self, Read};

pub(crate) fn len_bytes(length: usize) -> Vec<u8> {
    if length < 0x80 {
        return vec![length as u8];
    }
    let bytes = (length as u64).to_be_bytes();
    let skip = bytes.iter().take_while(|byte| **byte == 0).count();
    let mut out = vec![0x80 | (8 - skip) as u8];
    out.extend_from_slice(&bytes[skip..]);
    out
}

pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(len_bytes(content.len()));
    out.extend_from_slice(content);
    out
}

pub fn int(tag: u8, value: i64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut start = 0;
    while start < 7 && ((bytes[start] == 0 && bytes[start + 1] & 0x80 == 0) || (bytes[start] == 0xff && bytes[start + 1] & 0x80 != 0)) {
        start += 1;
    }
    tlv(tag, &bytes[start..])
}

pub fn oct(tag: u8, bytes: &[u8]) -> Vec<u8> {
    tlv(tag, bytes)
}

pub fn boolean(value: bool) -> Vec<u8> {
    tlv(0x01, &[if value { 0xff } else { 0 }])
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
            let (element, consumed) = parse(rest).expect("well-formed child element");
            out.push(element);
            rest = &rest[consumed..];
        }
        out
    }
    pub fn int(&self) -> i64 {
        let mut value: i64 = if self.content.first().is_some_and(|byte| byte & 0x80 != 0) { -1 } else { 0 };
        for byte in &self.content {
            value = (value << 8) | i64::from(*byte);
        }
        value
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.content).into_owned()
    }
}

/// The length octets of an element: the value and the number of header bytes, or None when `buffer` ends inside them.
fn parse_length(buffer: &[u8]) -> Option<(usize, usize)> {
    let first = *buffer.get(1)? as usize;
    if first & 0x80 == 0 {
        return Some((first, 2));
    }
    let count = first & 0x7f;
    let length_bytes = buffer.get(2..2 + count)?;
    Some((length_bytes.iter().fold(0usize, |length, byte| (length << 8) | *byte as usize), 2 + count))
}

/// Parses one element from the front of `buf`; returns it and the number of bytes consumed.
pub fn parse(buffer: &[u8]) -> Option<(El, usize)> {
    let tag = *buffer.first()?;
    let (length, header) = parse_length(buffer)?;
    let content = buffer.get(header..header + length)?.to_vec();
    Some((El { tag, content }, header + length))
}

/// Reads one complete TLV from a stream (the raw bytes, header included).
pub(crate) fn read_frame<R: Read>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut raw = vec![0u8; 2];
    reader.read_exact(&mut raw)?;
    let length = if raw[1] & 0x80 == 0 {
        raw[1] as usize
    } else {
        let count = (raw[1] & 0x7f) as usize;
        let mut length_bytes = vec![0u8; count];
        reader.read_exact(&mut length_bytes)?;
        raw.extend_from_slice(&length_bytes);
        length_bytes.iter().fold(0usize, |length, byte| (length << 8) | *byte as usize)
    };
    let at = raw.len();
    raw.resize(at + length, 0);
    reader.read_exact(&mut raw[at..])?;
    Ok(raw)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
