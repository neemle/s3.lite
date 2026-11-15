//! Go `net.LookupSRV` (DOS-83: LDAP `srv_record_name`).
//!
//! A small DNS client over UDP (TCP when the answer is truncated) that follows Go's pure resolver where it is visible:
//! resolv.conf (nameserver / search / domain / options ndots timeout attempts), `dnsConfig.nameList` search order,
//! RFC 2782 ordering (priority, then a weighted shuffle within a priority), the `DNSError` text
//! (`lookup <name> on <server>: <reason>`) and the target validation of `Resolver.LookupSRV`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use anyhow::{anyhow, Result};
use std::time::Duration;
use std::io::{Read, Write};
use std::sync::RwLock;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};

/// SRV - an SRV record (net.SRV).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SRV {
    pub Target: String,
    pub Port: u16,
    pub Priority: u16,
    pub Weight: u16,
}

/// DNSError - net.DNSError.
#[derive(Clone, Debug)]
pub struct DNSError {
    pub Err: String,
    pub Name: String,
    pub Server: String,
}

impl std::fmt::Display for DNSError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = format!("lookup {}", self.Name);
        if !self.Server.is_empty() {
            s += &format!(" on {}", self.Server);
        }
        write!(f, "{}: {}", s, self.Err)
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
        let mut c = DnsConf { servers: Vec::new(), search: Vec::new(), ndots: 1, timeout: Duration::from_secs(5), attempts: 2 };
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            match f.first().copied() {
                Some("nameserver") if f.len() > 1 && c.servers.len() < 3 => c.servers.push(joinHostPort53(f[1])),
                Some("domain") if f.len() > 1 => c.search = vec![ensureRooted(f[1])],
                Some("search") => c.search = f[1..].iter().map(|s| ensureRooted(s)).collect(),
                Some("options") => c.options(&f[1..]),
                _ => {}
            }
        }
        if c.servers.is_empty() {
            c.servers = vec!["127.0.0.1:53".to_string(), "[::1]:53".to_string()];
        }
        if c.search.is_empty() {
            c.search = defaultSearch(hostname);
        }
        c
    }

    fn options(&mut self, opts: &[&str]) {
        for o in opts {
            if let Some(n) = o.strip_prefix("ndots:") {
                self.ndots = n.parse::<usize>().unwrap_or(1).min(15);
            } else if let Some(n) = o.strip_prefix("timeout:") {
                self.timeout = Duration::from_secs(n.parse::<u64>().unwrap_or(5).clamp(1, 30));
            } else if let Some(n) = o.strip_prefix("attempts:") {
                self.attempts = n.parse::<usize>().unwrap_or(2).max(1);
            }
        }
    }

    /// nameList - the fully qualified names to try, in order (dnsConfig.nameList).
    pub fn nameList(&self, name: &str) -> Vec<String> {
        let l = name.len();
        let rooted = l > 0 && name.ends_with('.');
        if l > 254 || (l == 254 && !rooted) {
            return Vec::new();
        }
        if rooted {
            return vec![name.to_string()];
        }
        let hasNdots = name.matches('.').count() >= self.ndots;
        let name = format!("{}.", name);
        let mut names = Vec::new();
        if hasNdots {
            names.push(name.clone());
        }
        for suffix in &self.search {
            let fqdn = format!("{}{}", name, suffix);
            if fqdn.len() <= 254 {
                names.push(fqdn);
            }
        }
        if !hasNdots {
            names.push(name);
        }
        names
    }
}

// defaultSearch - the search list when resolv.conf has none: the domain part of the host name
fn defaultSearch(hostname: &str) -> Vec<String> {
    match hostname.find('.') {
        Some(i) if i + 1 < hostname.len() => vec![ensureRooted(&hostname[i + 1..])],
        _ => Vec::new(),
    }
}

fn joinHostPort53(h: &str) -> String {
    if h.contains(':') {
        format!("[{}]:53", h)
    } else {
        format!("{}:53", h)
    }
}

fn ensureRooted(s: &str) -> String {
    if s.ends_with('.') {
        s.to_string()
    } else {
        format!("{}.", s)
    }
}

static RESOLVER_OVERRIDE: RwLock<Option<DnsConf>> = RwLock::new(None);

/// SetResolverConf replaces the resolver configuration `LookupSRV` uses (`None` restores the system one,
/// /etc/resolv.conf). Process-wide; meant for hermetic setups (tests, containers without a usable resolv.conf).
pub fn SetResolverConf(conf: Option<DnsConf>) {
    // the lock is only held for a plain assignment or clone, so it can't be poisoned
    if let Ok(mut slot) = RESOLVER_OVERRIDE.write() {
        *slot = conf;
    }
}

// resolverConf - the override when one is set, otherwise the system configuration.
fn resolverConf() -> DnsConf {
    if let Ok(slot) = RESOLVER_OVERRIDE.read() {
        if let Some(c) = slot.as_ref() {
            return c.clone();
        }
    }
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    DnsConf::parse(&text, host.trim())
}

/// LookupSRV - net.LookupSRV with the resolver configuration (see `SetResolverConf`): the cname of the first record
/// and the records ordered by priority (random by weight within a priority).
pub fn LookupSRV(service: &str, proto: &str, name: &str) -> Result<(String, Vec<SRV>)> {
    LookupSRVWith(&resolverConf(), service, proto, name)
}

/// LookupSRVWith - LookupSRV with an explicit resolver configuration.
pub fn LookupSRVWith(conf: &DnsConf, service: &str, proto: &str, name: &str) -> Result<(String, Vec<SRV>)> {
    let target = if service.is_empty() && proto.is_empty() { name.to_string() } else { format!("_{}._{}.{}", service, proto, name) };
    let (cname, mut addrs) = lookup(conf, &target)?;
    sortByPriorityWeight(&mut addrs);
    if !cname.is_empty() && !isDomainName(&cname) {
        return Err(DNSError { Err: "SRV header name is invalid".into(), Name: name.to_string(), Server: String::new() }.into());
    }
    let good: Vec<SRV> = addrs.iter().filter(|a| isDomainName(&a.Target)).cloned().collect();
    if good.len() != addrs.len() {
        let err = DNSError { Err: "DNS response contained records which contain invalid names".into(), Name: name.to_string(), Server: String::new() };
        return Err(err.into());
    }
    Ok((cname, good))
}

// lookup - tries every candidate name against the servers, returns the first answer with SRV records.
fn lookup(conf: &DnsConf, target: &str) -> Result<(String, Vec<SRV>)> {
    let mut last = DNSError { Err: "no such host".into(), Name: target.to_string(), Server: String::new() };
    for fqdn in conf.nameList(target) {
        for _attempt in 0..conf.attempts {
            match tryServers(conf, &fqdn, target) {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => {}
                Err(e) => last = e,
            }
        }
    }
    Err(last.into())
}

// tryServers - one attempt: the servers in order until one answers; the last failure is reported as a DNSError
fn tryServers(conf: &DnsConf, fqdn: &str, target: &str) -> std::result::Result<Option<(String, Vec<SRV>)>, DNSError> {
    let mut last = None;
    for server in &conf.servers {
        let fail = |why: &str| DNSError { Err: why.to_string(), Name: target.to_string(), Server: server.clone() };
        match exchange(conf, server, fqdn) {
            Ok(Reply::Answers(cname, addrs)) => return Ok(Some((cname, addrs))),
            Ok(Reply::NoSuchHost) => return Err(fail("no such host")),
            Ok(Reply::Misbehaving) => last = Some(fail("server misbehaving")),
            Err(e) => last = Some(fail(&e)),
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
    let q = buildQuery(id, fqdn)?;
    let mut resp = udpExchange(conf, server, &q).map_err(|e| ioMessage(&e, server))?;
    if resp.len() >= 4 && resp[2] & 0x02 != 0 {
        resp = tcpExchange(conf, server, &q).map_err(|e| ioMessage(&e, server))?;
    }
    parseReply(id, &resp)
}

fn ioMessage(e: &std::io::Error, _server: &str) -> String {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => "i/o timeout".to_string(),
        std::io::ErrorKind::ConnectionRefused => "connection refused".to_string(),
        _ => e.to_string(),
    }
}

// firstAddr - the first address of a resolved server name.
fn firstAddr(addrs: &mut dyn Iterator<Item = SocketAddr>) -> std::io::Result<SocketAddr> {
    match addrs.next() {
        Some(a) => Ok(a),
        None => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad server")),
    }
}

fn udpExchange(conf: &DnsConf, server: &str, q: &[u8]) -> std::io::Result<Vec<u8>> {
    let addr = firstAddr(&mut server.to_socket_addrs()?)?;
    let sock = UdpSocket::bind(if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
    sock.set_read_timeout(Some(conf.timeout))?;
    sock.connect(addr)?;
    sock.send(q)?;
    let mut buf = vec![0u8; 65535];
    let n = sock.recv(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

fn tcpExchange(conf: &DnsConf, server: &str, q: &[u8]) -> std::io::Result<Vec<u8>> {
    let addr = firstAddr(&mut server.to_socket_addrs()?)?;
    let mut s = TcpStream::connect_timeout(&addr, conf.timeout)?;
    s.set_read_timeout(Some(conf.timeout))?;
    let mut msg = (q.len() as u16).to_be_bytes().to_vec();
    msg.extend_from_slice(q);
    s.write_all(&msg)?;
    let mut l = [0u8; 2];
    s.read_exact(&mut l)?;
    let mut buf = vec![0u8; u16::from_be_bytes(l) as usize];
    s.read_exact(&mut buf)?;
    Ok(buf)
}

fn buildQuery(id: u16, fqdn: &str) -> std::result::Result<Vec<u8>, String> {
    let mut m = Vec::new();
    m.extend_from_slice(&id.to_be_bytes());
    m.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD, one question
    for label in fqdn.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("invalid domain name".to_string());
        }
        m.push(label.len() as u8);
        m.extend_from_slice(label.as_bytes());
    }
    m.push(0);
    m.extend_from_slice(&[0, 33, 0, 1]); // SRV, IN
    Ok(m)
}

fn parseReply(id: u16, m: &[u8]) -> std::result::Result<Reply, String> {
    if m.len() < 12 || u16::from_be_bytes([m[0], m[1]]) != id {
        return Err("server misbehaving".to_string());
    }
    match m[3] & 0x0f {
        0 => {}
        3 => return Ok(Reply::NoSuchHost),
        _ => return Ok(Reply::Misbehaving),
    }
    let (qd, an) = (u16::from_be_bytes([m[4], m[5]]) as usize, u16::from_be_bytes([m[6], m[7]]) as usize);
    let mut pos = 12;
    for _ in 0..qd {
        pos = skipName(m, pos)? + 4;
    }
    let (mut cname, mut out) = (String::new(), Vec::new());
    for _ in 0..an {
        let (name, typ, rd, rdlen) = readHeader(m, pos)?;
        if typ == 33 {
            out.push(readSRV(m, rd)?);
            if cname.is_empty() {
                cname = name;
            }
        }
        pos = rd + rdlen;
    }
    if out.is_empty() {
        return Ok(Reply::NoSuchHost);
    }
    Ok(Reply::Answers(cname, out))
}

// readHeader - owner name, type, rdata offset and rdata length of the resource record at `pos`
fn readHeader(m: &[u8], pos: usize) -> std::result::Result<(String, u16, usize, usize), String> {
    let (name, p) = readName(m, pos)?;
    let rr = m.get(p..p + 10).ok_or("short read")?;
    Ok((name, u16::from_be_bytes([rr[0], rr[1]]), p + 10, u16::from_be_bytes([rr[8], rr[9]]) as usize))
}

// readSRV - priority, weight, port and target of the SRV rdata at `rd`
fn readSRV(m: &[u8], rd: usize) -> std::result::Result<SRV, String> {
    let f = m.get(rd..rd + 6).ok_or("short read")?;
    let (target, _) = readName(m, rd + 6)?;
    Ok(SRV { Priority: u16::from_be_bytes([f[0], f[1]]), Weight: u16::from_be_bytes([f[2], f[3]]), Port: u16::from_be_bytes([f[4], f[5]]), Target: target })
}

fn skipName(m: &[u8], mut pos: usize) -> std::result::Result<usize, String> {
    loop {
        let l = *m.get(pos).ok_or("short read")? as usize;
        if l == 0 {
            return Ok(pos + 1);
        }
        if l & 0xc0 == 0xc0 {
            return Ok(pos + 2);
        }
        pos += 1 + l;
    }
}

// readName - a (possibly compressed) domain name, rooted: "ldap1.example.com."
fn readName(m: &[u8], mut pos: usize) -> std::result::Result<(String, usize), String> {
    let mut name = String::new();
    let mut end: Option<usize> = None;
    for _ in 0..128 {
        let l = *m.get(pos).ok_or("short read")? as usize;
        if l == 0 {
            if name.is_empty() {
                name.push('.');
            }
            return Ok((name, end.unwrap_or(pos + 1)));
        }
        if l & 0xc0 == 0xc0 {
            let lo = *m.get(pos + 1).ok_or("short read")? as usize;
            end.get_or_insert(pos + 2);
            pos = ((l & 0x3f) << 8) | lo;
            continue;
        }
        let label = m.get(pos + 1..pos + 1 + l).ok_or("short read")?;
        name.push_str(&String::from_utf8_lossy(label));
        name.push('.');
        pos += 1 + l;
    }
    Err("too many compression pointers".to_string())
}

// isDomainName - net.isDomainName
fn isDomainName(s: &str) -> bool {
    if s == "." {
        return true;
    }
    if s.is_empty() || s.len() > 254 || (s.len() == 254 && !s.ends_with('.')) {
        return false;
    }
    let (mut last, mut nonNumeric, mut partlen) = (b'.', false, 0);
    for &c in s.as_bytes() {
        if !domainByteOK(c, last, partlen) {
            return false;
        }
        nonNumeric |= c.is_ascii_alphabetic() || c == b'_' || c == b'-';
        partlen = if c == b'.' { 0 } else { partlen + 1 };
        last = c;
    }
    last != b'-' && partlen <= 63 && nonNumeric
}

// domainByteOK - may byte `c` follow `last` inside a label that already has `partlen` bytes
fn domainByteOK(c: u8, last: u8, partlen: usize) -> bool {
    match c {
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'0'..=b'9' => true,
        b'-' => last != b'.',
        b'.' => last != b'.' && last != b'-' && partlen <= 63,
        _ => false,
    }
}

// byPriorityWeight.sort: ascending priority and weight, then a weighted random order inside each priority (RFC 2782)
fn sortByPriorityWeight(s: &mut Vec<SRV>) {
    s.sort_by(|a, b| (a.Priority, a.Weight).cmp(&(b.Priority, b.Weight)));
    let mut i = 0;
    while i < s.len() {
        let mut j = i + 1;
        while j < s.len() && s[j].Priority == s[i].Priority {
            j += 1;
        }
        shuffleByWeight(&mut s[i..j]);
        i = j;
    }
}

fn shuffleByWeight(g: &mut [SRV]) {
    let mut sum: u32 = g.iter().map(|a| a.Weight as u32).sum();
    for i in 0..g.len() {
        let mut k = 0;
        let mut n = 0u32;
        if sum > 0 {
            n = rand::random::<u32>() % (sum + 1);
        }
        let mut acc = 0u32;
        for (idx, a) in g[i..].iter().enumerate() {
            acc += a.Weight as u32;
            k = idx;
            if acc >= n {
                break;
            }
        }
        g.swap(i, i + k);
        sum -= g[i].Weight as u32;
    }
}

#[cfg(test)]
#[path = "dns_srv_tests.rs"]
mod tests;
