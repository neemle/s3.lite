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
