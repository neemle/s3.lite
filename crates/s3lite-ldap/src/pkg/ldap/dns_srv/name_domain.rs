use anyhow::Result;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use crate::pkg::ldap::dns_srv::srv::SRV;

// readName - a (possibly compressed) domain name, rooted: "ldap1.example.com."
pub(super) fn read_name(message: &[u8], mut pos: usize) -> std::result::Result<(String, usize), String> {
    let mut name = String::new();
    let mut end: Option<usize> = None;
    for _ in 0..128 {
        let length = *message.get(pos).ok_or("short read")? as usize;
        if length == 0 {
            if name.is_empty() {
                name.push('.');
            }
            return Ok((name, end.unwrap_or(pos + 1)));
        }
        if length & 0xc0 == 0xc0 {
            let lo = *message.get(pos + 1).ok_or("short read")? as usize;
            end.get_or_insert(pos + 2);
            pos = ((length & 0x3f) << 8) | lo;
            continue;
        }
        let label = message.get(pos + 1..pos + 1 + length).ok_or("short read")?;
        name.push_str(&String::from_utf8_lossy(label));
        name.push('.');
        pos += 1 + length;
    }
    Err("too many compression pointers".to_string())
}

// isDomainName - net.isDomainName
pub(super) fn is_domain_name(text: &str) -> bool {
    if text == "." {
        return true;
    }
    if text.is_empty() || text.len() > 254 || (text.len() == 254 && !text.ends_with('.')) {
        return false;
    }
    let (mut last, mut non_numeric, mut partlen) = (b'.', false, 0);
    for &byte in text.as_bytes() {
        if !domain_byte_ok(byte, last, partlen) {
            return false;
        }
        non_numeric |= byte.is_ascii_alphabetic() || byte == b'_' || byte == b'-';
        partlen = if byte == b'.' { 0 } else { partlen + 1 };
        last = byte;
    }
    last != b'-' && partlen <= 63 && non_numeric
}

// domainByteOK - may byte `c` follow `last` inside a label that already has `partlen` bytes
pub(super) fn domain_byte_ok(byte: u8, last: u8, partlen: usize) -> bool {
    match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' => true,
        b'-' => last != b'.',
        b'.' => last != b'.' && last != b'-' && partlen <= 63,
        _ => false,
    }
}

// byPriorityWeight.sort: ascending priority and weight, then a weighted random order inside each priority (RFC 2782)
pub(super) fn sort_by_priority_weight(records: &mut Vec<SRV>) {
    records.sort_by(|left, right| (left.priority, left.weight).cmp(&(right.priority, right.weight)));
    let mut i = 0;
    while i < records.len() {
        let mut j = i + 1;
        while j < records.len() && records[j].priority == records[i].priority {
            j += 1;
        }
        shuffle_by_weight(&mut records[i..j]);
        i = j;
    }
}

pub(super) fn shuffle_by_weight(records: &mut [SRV]) {
    let mut sum: u32 = records.iter().map(|record| record.weight as u32).sum();
    for i in 0..records.len() {
        let mut k = 0;
        let mut n = 0u32;
        if sum > 0 {
            n = rand::random::<u32>() % (sum + 1);
        }
        let mut acc = 0u32;
        for (index, record) in records[i..].iter().enumerate() {
            acc += record.weight as u32;
            k = index;
            if acc >= n {
                break;
            }
        }
        records.swap(i, i + k);
        sum -= records[i].weight as u32;
    }
}
