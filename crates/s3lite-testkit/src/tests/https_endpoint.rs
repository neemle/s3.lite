//! An HTTPS endpoint on 127.0.0.1 whose certificate only the test authority of `fixtures/tls` vouches for.
use crate::ldap_server::tls;
use rustls::pki_types::{pem::PemObject as _, CertificateDer};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// The DER of the test authority.
pub fn authority_der() -> Vec<u8> {
    let pem = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/tls/ca.crt")).unwrap();
    CertificateDer::pem_slice_iter(&pem).next().unwrap().unwrap().as_ref().to_vec()
}

/// Answers every request with `200` and `body`; returns the port. The serving thread lives as long as the test process.
pub fn start(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = tls::server_config();
    std::thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            answer(config.clone(), tcp, body);
        }
    });
    port
}

fn answer(config: Arc<rustls::ServerConfig>, mut tcp: TcpStream, body: &str) {
    let mut connection = rustls::ServerConnection::new(config).unwrap();
    let mut stream = rustls::Stream::new(&mut connection, &mut tcp);
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read_exact(&mut byte).is_err() {
            return;
        }
        head.push(byte[0]);
    }
    let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let _ = stream.write_all(reply.as_bytes());
    connection.send_close_notify();
    let _ = connection.complete_io(&mut tcp);
}
