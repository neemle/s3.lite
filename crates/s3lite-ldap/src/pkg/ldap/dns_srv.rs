//! Go `net.LookupSRV` (DOS-83: LDAP `srv_record_name`).
//!
//! A small DNS client over UDP (TCP when the answer is truncated) that follows Go's pure resolver where it is visible:
//! resolv.conf (nameserver / search / domain / options ndots timeout attempts), `dnsConfig.nameList` search order,
//! RFC 2782 ordering (priority, then a weighted shuffle within a priority), the `DNSError` text
//! (`lookup <name> on <server>: <reason>`) and the target validation of `Resolver.LookupSRV`.
#![warn(unused_must_use)]
use anyhow::Result;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};

/// SRV - an SRV record (net.SRV).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SRV {
    pub target: String,
    pub port: u16,
    pub priority: u16,
    pub weight: u16,
}

/// DNSError - net.DNSError.
#[derive(Clone, Debug)]
pub(crate) struct DNSError {
    pub err: String,
    pub name: String,
    pub server: String,
}

impl std::fmt::Display for DNSError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = format!("lookup {}", self.name);
        if !self.server.is_empty() {
            text += &format!(" on {}", self.server);
        }
        write!(f, "{}: {}", text, self.err)
    }
}

impl std::error::Error for DNSError {}

/// DnsConf - the parts of /etc/resolv.conf the resolver uses.
#[derive(Clone, Debug)]
pub struct DnsConf {
    pub servers: Vec<String>,
    pub search: Vec<String>,
    pub ndots: usize,
    pub timeout: Duration,
    pub attempts: usize,
}

impl DnsConf {
    /// parse - dnsReadConfig of the contents of a resolv.conf (defaults: 127.0.0.1:53 and [::1]:53, ndots 1, 5s, 2 attempts).
    pub fn parse(text: &str, hostname: &str) -> DnsConf {
        let mut config = DnsConf { servers: Vec::new(), search: Vec::new(), ndots: 1, timeout: Duration::from_secs(5), attempts: 2 };
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.first().copied() {
                Some("nameserver") if f.len() > 1 && config.servers.len() < 3 => config.servers.push(join_host_port53(f[1])),
                Some("domain") if f.len() > 1 => config.search = vec![ensure_rooted(f[1])],
                Some("search") => config.search = f[1..].iter().map(|name| ensure_rooted(name)).collect(),
                Some("options") => config.options(&f[1..]),
                _ => {}
            }
        }
        if config.servers.is_empty() {
            config.servers = vec!["127.0.0.1:53".to_string(), "[::1]:53".to_string()];
        }
        if config.search.is_empty() {
            config.search = default_search(hostname);
        }
        config
    }

    fn options(&mut self, opts: &[&str]) {
        for option in opts {
            if let Some(n) = option.strip_prefix("ndots:") {
                self.ndots = n.parse::<usize>().unwrap_or(1).min(15);
            } else if let Some(n) = option.strip_prefix("timeout:") {
                self.timeout = Duration::from_secs(n.parse::<u64>().unwrap_or(5).clamp(1, 30));
            } else if let Some(n) = option.strip_prefix("attempts:") {
                self.attempts = n.parse::<usize>().unwrap_or(2).max(1);
            }
        }
    }

    /// nameList - the fully qualified names to try, in order (dnsConfig.nameList).
    pub fn name_list(&self, name: &str) -> Vec<String> {
        let length = name.len();
        let rooted = name.ends_with('.');
        if length > 254 || (length == 254 && !rooted) {
            return Vec::new();
        }
        if rooted {
            return vec![name.to_string()];
        }
        let has_ndots = name.matches('.').count() >= self.ndots;
        let name = format!("{}.", name);
        let mut names = Vec::new();
        if has_ndots {
            names.push(name.clone());
        }
        for suffix in &self.search {
            let fqdn = format!("{}{}", name, suffix);
            if fqdn.len() <= 254 {
                names.push(fqdn);
            }
        }
        if !has_ndots {
            names.push(name);
        }
        names
    }
}

// defaultSearch - the search list when resolv.conf has none: the domain part of the host name
fn default_search(hostname: &str) -> Vec<String> {
    match hostname.find('.') {
        Some(i) if i + 1 < hostname.len() => vec![ensure_rooted(&hostname[i + 1..])],
        _ => Vec::new(),
    }
}

fn join_host_port53(host: &str) -> String {
    if host.contains(':') {
        format!("[{}]:53", host)
    } else {
        format!("{}:53", host)
    }
}

fn ensure_rooted(text: &str) -> String {
    if text.ends_with('.') {
        text.to_string()
    } else {
        format!("{}.", text)
    }
}

// resolverConf - the system configuration (/etc/resolv.conf). A hermetic setup (tests, containers without a usable
// resolv.conf) names its own through `Config::Resolver` and `LookupSRVWith`.
fn resolver_conf() -> DnsConf {
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    DnsConf::parse(&text, host.trim())
}

/// LookupSRV - net.LookupSRV with the system resolver configuration: the cname of the first record
/// and the records ordered by priority (random by weight within a priority).
pub(crate) fn lookup_srv(service: &str, proto: &str, name: &str) -> Result<(String, Vec<SRV>)> {
    lookup_srv_with(&resolver_conf(), service, proto, name)
}

/// LookupSRVWith - LookupSRV with an explicit resolver configuration.
pub fn lookup_srv_with(conf: &DnsConf, service: &str, proto: &str, name: &str) -> Result<(String, Vec<SRV>)> {
    let target = if service.is_empty() && proto.is_empty() { name.to_string() } else { format!("_{}._{}.{}", service, proto, name) };
    let (cname, mut addrs) = lookup(conf, &target)?;
    sort_by_priority_weight(&mut addrs);
    if !is_domain_name(&cname) {
        return Err(DNSError { err: "SRV header name is invalid".into(), name: name.to_string(), server: String::new() }.into());
    }
    let good: Vec<SRV> = addrs.iter().filter(|record| is_domain_name(&record.target)).cloned().collect();
    if good.len() != addrs.len() {
        let error = DNSError { err: "DNS response contained records which contain invalid names".into(), name: name.to_string(), server: String::new() };
        return Err(error.into());
    }
    Ok((cname, good))
}

// lookup - tries every candidate name against the servers, returns the first answer with SRV records.
fn lookup(conf: &DnsConf, target: &str) -> Result<(String, Vec<SRV>)> {
    let mut last = DNSError { err: "no such host".into(), name: target.to_string(), server: String::new() };
    for fqdn in conf.name_list(target) {
        for _attempt in 0..conf.attempts {
            match try_servers(conf, &fqdn, target) {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => {}
                Err(error) => last = error,
            }
        }
    }
    Err(last.into())
}

// tryServers - one attempt: the servers in order until one answers; the last failure is reported as a DNSError
fn try_servers(conf: &DnsConf, fqdn: &str, target: &str) -> std::result::Result<Option<(String, Vec<SRV>)>, DNSError> {
    let mut last = None;
    for server in &conf.servers {
        let fail = |why: &str| DNSError { err: why.to_string(), name: target.to_string(), server: server.clone() };
        match exchange(conf, server, fqdn) {
            Ok(Reply::Answers(cname, addrs)) => return Ok(Some((cname, addrs))),
            Ok(Reply::NoSuchHost) => return Err(fail("no such host")),
            Ok(Reply::Misbehaving) => last = Some(fail("server misbehaving")),
            Err(error) => last = Some(fail(&error)),
        }
    }
    last.map_or(Ok(None), Err)
}

enum Reply {
    Answers(String, Vec<SRV>),
    NoSuchHost,
    Misbehaving,
}

fn exchange(conf: &DnsConf, server: &str, fqdn: &str) -> std::result::Result<Reply, String> {
    let id: u16 = rand::random();
    let query = build_query(id, fqdn)?;
    let address = server_address(server).map_err(|error| io_message(&error, server))?;
    let mut response = udp_exchange(conf, &address, &query).map_err(|error| io_message(&error, server))?;
    if response.len() >= 4 && response[2] & 0x02 != 0 {
        response = tcp_exchange(conf, &address, &query).map_err(|error| io_message(&error, server))?;
    }
    parse_reply(id, &response)
}

fn io_message(error: &std::io::Error, _server: &str) -> String {
    match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => "i/o timeout".to_string(),
        std::io::ErrorKind::ConnectionRefused => "connection refused".to_string(),
        _ => error.to_string(),
    }
}

// firstAddr - the first address of a resolved server name.
fn first_addr(addrs: &mut dyn Iterator<Item = SocketAddr>) -> std::io::Result<SocketAddr> {
    addrs
        .next()
        .ok_or(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad server"))
}

// The first address of `server` ("host:port"); a text that does not resolve is the error of the resolution.
fn server_address(server: &str) -> std::io::Result<SocketAddr> {
    first_addr(&mut server.to_socket_addrs()?)
}

// The local address a UDP socket binds to for a server at `address`: the wildcard of the same family, any port.
fn wildcard_for(address: &SocketAddr) -> SocketAddr {
    let wildcards = [IpAddr::V4(Ipv4Addr::UNSPECIFIED), IpAddr::V6(Ipv6Addr::UNSPECIFIED)];
    SocketAddr::new(wildcards[usize::from(address.is_ipv6())], 0)
}

// Each step hands the socket to the next one and an error ends the chain: the steps cannot be told apart by a caller anyway.
fn udp_exchange(conf: &DnsConf, address: &SocketAddr, query: &[u8]) -> std::io::Result<Vec<u8>> {
    UdpSocket::bind(wildcard_for(address))
        .and_then(|sock| sock.set_read_timeout(Some(conf.timeout)).map(|()| sock))
        .and_then(|sock| sock.connect(address).map(|()| sock))
        .and_then(|sock| sock.send(query).map(|_| sock))
        .and_then(|sock| {
            let mut buffer = vec![0u8; 65535];
            sock.recv(&mut buffer).map(|received| {
                buffer.truncate(received);
                buffer
            })
        })
}

fn tcp_exchange(conf: &DnsConf, address: &SocketAddr, query: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect_timeout(address, conf.timeout)?;
    // connect_timeout refused a zero timeout already, so the read timeout of the same value is accepted
    let _ = stream.set_read_timeout(Some(conf.timeout));
    let mut message = (query.len() as u16).to_be_bytes().to_vec();
    message.extend_from_slice(query);
    stream.write_all(&message).and_then(|()| read_length_prefixed(&mut stream))
}

// One DNS message of a TCP stream: two bytes of length, then the message.
fn read_length_prefixed(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut length_prefix = [0u8; 2];
    stream.read_exact(&mut length_prefix).and_then(|()| {
        let mut buffer = vec![0u8; u16::from_be_bytes(length_prefix) as usize];
        stream.read_exact(&mut buffer).map(|()| buffer)
    })
}

fn build_query(id: u16, fqdn: &str) -> std::result::Result<Vec<u8>, String> {
    let mut reply = Vec::new();
    reply.extend_from_slice(&id.to_be_bytes());
    reply.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD, one question
    for label in fqdn.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("invalid domain name".to_string());
        }
        reply.push(label.len() as u8);
        reply.extend_from_slice(label.as_bytes());
    }
    reply.push(0);
    reply.extend_from_slice(&[0, 33, 0, 1]); // SRV, IN
    Ok(reply)
}

fn parse_reply(id: u16, message: &[u8]) -> std::result::Result<Reply, String> {
    if message.len() < 12 || u16::from_be_bytes([message[0], message[1]]) != id {
        return Err("server misbehaving".to_string());
    }
    match message[3] & 0x0f {
        0 => {}
        3 => return Ok(Reply::NoSuchHost),
        _ => return Ok(Reply::Misbehaving),
    }
    let (qd, an) = (u16::from_be_bytes([message[4], message[5]]) as usize, u16::from_be_bytes([message[6], message[7]]) as usize);
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_name(message, pos)? + 4;
    }
    let (mut cname, mut out) = (String::new(), Vec::new());
    for _ in 0..an {
        let (name, typ, reader, rdlen) = read_header(message, pos)?;
        if typ == 33 {
            out.push(read_srv(message, reader)?);
            if cname.is_empty() {
                cname = name;
            }
        }
        pos = reader + rdlen;
    }
    if out.is_empty() {
        return Ok(Reply::NoSuchHost);
    }
    Ok(Reply::Answers(cname, out))
}

// readHeader - owner name, type, rdata offset and rdata length of the resource record at `pos`
fn read_header(message: &[u8], pos: usize) -> std::result::Result<(String, u16, usize, usize), String> {
    let (name, position) = read_name(message, pos)?;
    let rr = message.get(position..position + 10).ok_or("short read")?;
    Ok((name, u16::from_be_bytes([rr[0], rr[1]]), position + 10, u16::from_be_bytes([rr[8], rr[9]]) as usize))
}

// readSRV - priority, weight, port and target of the SRV rdata at `rd`
fn read_srv(message: &[u8], reader: usize) -> std::result::Result<SRV, String> {
    let f = message.get(reader..reader + 6).ok_or("short read")?;
    let (target, _) = read_name(message, reader + 6)?;
    Ok(SRV { priority: u16::from_be_bytes([f[0], f[1]]), weight: u16::from_be_bytes([f[2], f[3]]), port: u16::from_be_bytes([f[4], f[5]]), target: target })
}

fn skip_name(message: &[u8], mut pos: usize) -> std::result::Result<usize, String> {
    loop {
        let length = *message.get(pos).ok_or("short read")? as usize;
        if length == 0 {
            return Ok(pos + 1);
        }
        if length & 0xc0 == 0xc0 {
            return Ok(pos + 2);
        }
        pos += 1 + length;
    }
}

// readName - a (possibly compressed) domain name, rooted: "ldap1.example.com."
fn read_name(message: &[u8], mut pos: usize) -> std::result::Result<(String, usize), String> {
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
fn is_domain_name(text: &str) -> bool {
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
fn domain_byte_ok(byte: u8, last: u8, partlen: usize) -> bool {
    match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' => true,
        b'-' => last != b'.',
        b'.' => last != b'.' && last != b'-' && partlen <= 63,
        _ => false,
    }
}

// byPriorityWeight.sort: ascending priority and weight, then a weighted random order inside each priority (RFC 2782)
fn sort_by_priority_weight(records: &mut Vec<SRV>) {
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

fn shuffle_by_weight(records: &mut [SRV]) {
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

#[cfg(test)]
#[path = "dns_srv_tests.rs"]
mod tests;
