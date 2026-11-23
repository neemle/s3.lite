use anyhow::Result;
use std::time::Duration;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use crate::pkg::ldap::dns_srv::srv::SRV;

pub(super) enum Reply {
    Answers(String, Vec<SRV>),
    NoSuchHost,
    Misbehaving,
}
