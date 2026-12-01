use anyhow::Result;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;
use crate::pkg::ldap::dns_srv::SRV;
use crate::pkg::ldap::dns_srv::DNSError;
use crate::pkg::ldap::dns_srv::DnsConf;
use crate::pkg::ldap::dns_srv::name_domain::{is_domain_name, read_name, sort_by_priority_weight};
use crate::pkg::ldap::dns_srv::reply::Reply;

trait DnsTransport {
    fn udp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> std::io::Result<Vec<u8>>;
    fn tcp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> std::io::Result<Vec<u8>>;
}

struct UdpOperations<S> {
    bind: fn(SocketAddr) -> std::io::Result<S>,
    set_read_timeout: fn(&S, Option<Duration>) -> std::io::Result<()>,
    connect: fn(&S, SocketAddr) -> std::io::Result<()>,
    send: fn(&S, &[u8]) -> std::io::Result<usize>,
    receive: fn(&S, &mut [u8]) -> std::io::Result<usize>,
}

const UDP_OPERATIONS: UdpOperations<UdpSocket> = UdpOperations {
    bind: UdpSocket::bind,
    set_read_timeout: UdpSocket::set_read_timeout,
    connect: UdpSocket::connect,
    send: UdpSocket::send,
    receive: UdpSocket::recv,
};

struct TcpOperations<S> {
    connect: fn(&SocketAddr, Duration) -> std::io::Result<S>,
    set_read_timeout: fn(&S, Option<Duration>) -> std::io::Result<()>,
}

const TCP_OPERATIONS: TcpOperations<TcpStream> = TcpOperations {
    connect: TcpStream::connect_timeout,
    set_read_timeout: TcpStream::set_read_timeout,
};

struct SocketTransport<U, T> {
    udp: UdpOperations<U>,
    tcp: TcpOperations<T>,
}

// defaultSearch - the search list when resolv.conf has none: the domain part of the host name
pub(super) fn default_search(hostname: &str) -> Vec<String> {
    match hostname.find('.') {
        Some(i) if i + 1 < hostname.len() => vec![ensure_rooted(&hostname[i + 1..])],
        _ => Vec::new(),
    }
}

pub(super) fn join_host_port53(host: &str) -> String {
    if host.contains(':') {
        format!("[{}]:53", host)
    } else {
        format!("{}:53", host)
    }
}

pub(super) fn ensure_rooted(text: &str) -> String {
    if text.ends_with('.') {
        text.to_string()
    } else {
        format!("{}.", text)
    }
}

// resolverConf - the system configuration (/etc/resolv.conf). A hermetic setup (tests, containers without a usable
// resolv.conf) names its own through `Config::Resolver` and `LookupSRVWith`.
pub(crate) fn resolver_conf() -> DnsConf {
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
    let transport = SocketTransport { udp: UDP_OPERATIONS, tcp: TCP_OPERATIONS };
    lookup_srv_with_transport(conf, service, proto, name, &transport)
}

fn lookup_srv_with_transport(conf: &DnsConf, service: &str, proto: &str, name: &str, transport: &dyn DnsTransport) -> Result<(String, Vec<SRV>)> {
    let target = if service.is_empty() && proto.is_empty() { name.to_string() } else { format!("_{}._{}.{}", service, proto, name) };
    let (cname, mut addrs) = lookup(conf, &target, transport)?;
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
fn lookup(conf: &DnsConf, target: &str, transport: &dyn DnsTransport) -> Result<(String, Vec<SRV>)> {
    let mut last = DNSError { err: "no such host".into(), name: target.to_string(), server: String::new() };
    for fqdn in conf.name_list(target) {
        for _attempt in 0..conf.attempts {
            match try_servers(conf, &fqdn, target, transport) {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => {}
                Err(error) => last = error,
            }
        }
    }
    Err(last.into())
}

// tryServers - one attempt: the servers in order until one answers; the last failure is reported as a DNSError
fn try_servers(conf: &DnsConf, fqdn: &str, target: &str, transport: &dyn DnsTransport) -> std::result::Result<Option<(String, Vec<SRV>)>, DNSError> {
    let mut last = None;
    for server in &conf.servers {
        let fail = |why: &str| DNSError { err: why.to_string(), name: target.to_string(), server: server.clone() };
        match exchange(conf, server, fqdn, transport) {
            Ok(Reply::Answers(cname, addrs)) => return Ok(Some((cname, addrs))),
            Ok(Reply::NoSuchHost) => return Err(fail("no such host")),
            Ok(Reply::Misbehaving) => last = Some(fail("server misbehaving")),
            Err(error) => last = Some(fail(&error)),
        }
    }
    last.map_or(Ok(None), Err)
}

fn exchange(conf: &DnsConf, server: &str, fqdn: &str, transport: &dyn DnsTransport) -> std::result::Result<Reply, String> {
    let id: u16 = rand::random();
    let query = build_query(id, fqdn)?;
    let address = server_address(server).map_err(|error| io_message(&error, server))?;
    let mut response = transport.udp(&address, conf.timeout, &query).map_err(|error| io_message(&error, server))?;
    if response.len() >= 4 && response[2] & 0x02 != 0 {
        response = transport.tcp(&address, conf.timeout, &query).map_err(|error| io_message(&error, server))?;
    }
    parse_reply(id, &response)
}

pub(crate) fn io_message(error: &std::io::Error, _server: &str) -> String {
    match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => "i/o timeout".to_string(),
        std::io::ErrorKind::ConnectionRefused => "connection refused".to_string(),
        _ => error.to_string(),
    }
}

// firstAddr - the first address of a resolved server name.
pub(crate) fn first_addr(addrs: &mut dyn Iterator<Item = SocketAddr>) -> std::io::Result<SocketAddr> {
    addrs
        .next()
        .ok_or(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad server"))
}

// The first address of `server` ("host:port"); a text that does not resolve is the error of the resolution.
pub(crate) fn server_address(server: &str) -> std::io::Result<SocketAddr> {
    first_addr(&mut server.to_socket_addrs()?)
}

// The local address a UDP socket binds to for a server at `address`: the wildcard of the same family, any port.
pub(crate) fn wildcard_for(address: &SocketAddr) -> SocketAddr {
    let wildcards = [IpAddr::V4(Ipv4Addr::UNSPECIFIED), IpAddr::V6(Ipv6Addr::UNSPECIFIED)];
    SocketAddr::new(wildcards[usize::from(address.is_ipv6())], 0)
}

impl<U, T: Read + Write> DnsTransport for SocketTransport<U, T> {
    fn udp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> std::io::Result<Vec<u8>> {
        let socket = (self.udp.bind)(wildcard_for(address))?;
        (self.udp.set_read_timeout)(&socket, Some(timeout))?;
        (self.udp.connect)(&socket, *address)?;
        (self.udp.send)(&socket, query)?;
        receive_udp_reply(|buffer| (self.udp.receive)(&socket, buffer))
    }

    fn tcp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> std::io::Result<Vec<u8>> {
        let mut stream = (self.tcp.connect)(address, timeout)?;
        // The connect timeout also applies to reading the reply.
        let _ = (self.tcp.set_read_timeout)(&stream, Some(timeout));
        exchange_tcp_query(&mut stream, query)
    }
}

fn receive_udp_reply(receive: impl FnOnce(&mut [u8]) -> std::io::Result<usize>) -> std::io::Result<Vec<u8>> {
    let mut buffer = vec![0u8; 65535];
    let received = receive(&mut buffer)?;
    buffer.truncate(received);
    Ok(buffer)
}

fn exchange_tcp_query(stream: &mut (impl Read + Write), query: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut message = (query.len() as u16).to_be_bytes().to_vec();
    message.extend_from_slice(query);
    stream.write_all(&message)?;
    read_length_prefixed(stream)
}

// One DNS message of a TCP stream: two bytes of length, then the message.
fn read_length_prefixed(stream: &mut dyn Read) -> std::io::Result<Vec<u8>> {
    let mut length_prefix = [0u8; 2];
    stream.read_exact(&mut length_prefix).and_then(|()| {
        let mut buffer = vec![0u8; u16::from_be_bytes(length_prefix) as usize];
        stream.read_exact(&mut buffer).map(|()| buffer)
    })
}

pub(crate) fn build_query(id: u16, fqdn: &str) -> std::result::Result<Vec<u8>, String> {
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

pub(crate) fn parse_reply(id: u16, message: &[u8]) -> std::result::Result<Reply, String> {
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
pub(crate) fn read_header(message: &[u8], pos: usize) -> std::result::Result<(String, u16, usize, usize), String> {
    let (name, position) = read_name(message, pos)?;
    let rr = message.get(position..position + 10).ok_or("short read")?;
    Ok((name, u16::from_be_bytes([rr[0], rr[1]]), position + 10, u16::from_be_bytes([rr[8], rr[9]]) as usize))
}

// readSRV - priority, weight, port and target of the SRV rdata at `rd`
pub(crate) fn read_srv(message: &[u8], reader: usize) -> std::result::Result<SRV, String> {
    let f = message.get(reader..reader + 6).ok_or("short read")?;
    let (target, _) = read_name(message, reader + 6)?;
    Ok(SRV { priority: u16::from_be_bytes([f[0], f[1]]), weight: u16::from_be_bytes([f[2], f[3]]), port: u16::from_be_bytes([f[4], f[5]]), target: target })
}

pub(crate) fn skip_name(message: &[u8], mut pos: usize) -> std::result::Result<usize, String> {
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

#[cfg(test)]
#[path = "dns_lookup_tests.rs"]
mod tests;
