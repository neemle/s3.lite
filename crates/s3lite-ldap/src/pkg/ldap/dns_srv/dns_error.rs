use anyhow::Result;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};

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
