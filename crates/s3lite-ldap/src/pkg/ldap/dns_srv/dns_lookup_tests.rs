use super::{
    DnsConf, DnsTransport, SocketTransport, TcpOperations, UdpOperations, build_query, exchange_tcp_query,
    lookup_srv_with_transport, read_length_prefixed, read_name, receive_udp_reply,
};
use crate::pkg::ldapv3::transport_tests::CapturedStream;
use std::cell::RefCell;
use std::io::{self, Cursor};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protocol {
    Udp,
    Tcp,
}

struct Script<F>(F);

impl<F> DnsTransport for Script<F>
where
    F: Fn(Protocol, SocketAddr, Duration, &[u8]) -> io::Result<Vec<u8>>,
{
    fn udp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> io::Result<Vec<u8>> {
        (self.0)(Protocol::Udp, *address, timeout, query)
    }

    fn tcp(&self, address: &SocketAddr, timeout: Duration, query: &[u8]) -> io::Result<Vec<u8>> {
        (self.0)(Protocol::Tcp, *address, timeout, query)
    }
}

fn response(query: &[u8], flags: u8, status: u8, records: &[(u16, u16, &str)]) -> Vec<u8> {
    let mut message = query.to_vec();
    message[2] = 0x80 | flags;
    message[3] = status;
    message[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
    for &(priority, port, target) in records {
        message.extend_from_slice(&[0xc0, 12, 0, 33, 0, 1, 0, 0, 0, 60]);
        let mut data = Vec::new();
        data.extend_from_slice(&priority.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&port.to_be_bytes());
        for label in target.trim_end_matches('.').split('.') {
            data.push(u8::try_from(label.len()).unwrap());
            data.extend_from_slice(label.as_bytes());
        }
        data.push(0);
        message.extend_from_slice(&(data.len() as u16).to_be_bytes());
        message.extend(data);
    }
    message
}

fn udp_peer() -> UdpOperations<RefCell<Vec<u8>>> {
    UdpOperations {
        bind: |local| {
            assert_eq!(local, "[::]:0".parse().unwrap());
            Ok(RefCell::new(Vec::new()))
        },
        set_read_timeout: |_, timeout| {
            assert_eq!(timeout, Some(Duration::from_secs(7)));
            Ok(())
        },
        connect: |_, remote| {
            assert_eq!(remote, "[2001:db8::53]:53".parse().unwrap());
            Ok(())
        },
        send: |query, bytes| {
            query.borrow_mut().extend_from_slice(bytes);
            Ok(bytes.len())
        },
        receive: |query, buffer| {
            let packet = response(&query.borrow(), 0, 0, &[(0, 636, "directory.example.")]);
            buffer[..packet.len()].copy_from_slice(&packet);
            Ok(packet.len())
        },
    }
}

fn tcp_peer() -> TcpOperations<CapturedStream> {
    TcpOperations {
        connect: |address, timeout| {
            assert_eq!(*address, "[2001:db8::53]:53".parse().unwrap());
            assert_eq!(timeout, Duration::from_secs(7));
            let query = build_query(0x1234, "_ldap._tcp.example.").unwrap();
            let reply = response(&query, 0, 0, &[(0, 636, "directory.example.")]);
            let mut bytes = vec![0, u8::try_from(reply.len()).unwrap()];
            bytes.extend(reply);
            Ok(CapturedStream::new(bytes, Arc::default()))
        },
        set_read_timeout: |_, timeout| {
            assert_eq!(timeout, Some(Duration::from_secs(7)));
            Ok(())
        },
    }
}

#[path = "dns_lookup_tests/srv_short_tests.rs"]
mod srv_short_tests;
#[path = "dns_lookup_tests/dns_tcp_tests.rs"]
mod dns_tcp_tests;
