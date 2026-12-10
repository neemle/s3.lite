use super::conn_stream::{ConnStream, Socket};
use super::no_verify::NoVerify;
use super::tls_dial::{
    connect_any_with, connect_tcp_with, dial_direct_with, dial_opts_with, dial_resolved_with,
    tls_config_from_certificates, tls_config_with_roots,
};
use super::{
    CONTROL_TYPE_PAGING, Conn, DialOpt, ERROR_EMPTY_PASSWORD, ERROR_NETWORK, LDAP_RESULT_CONNECT_ERROR,
    LDAP_RESULT_INVALID_CREDENTIALS, SCOPE_WHOLE_SUBTREE, SearchRequest, get_ldap_error,
    is_error_with_code,
};
use s3lite_testkit::ldap_server::{ber, fake, tls};
use std::cell::Cell;
use std::io::{self, Cursor, Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type SocketConnector = fn(&str, u16, Option<Duration>) -> anyhow::Result<Socket>;

pub(crate) struct CapturedStream {
    replies: Cursor<Vec<u8>>,
    requests: Arc<Mutex<Vec<u8>>>,
    write_error: Option<io::ErrorKind>,
}

impl CapturedStream {
    pub(crate) fn new(replies: Vec<u8>, requests: Arc<Mutex<Vec<u8>>>) -> Self {
        Self { replies: Cursor::new(replies), requests, write_error: None }
    }

    pub(crate) fn rejecting_writes(kind: io::ErrorKind) -> Self {
        Self {
            write_error: Some(kind),
            ..Self::new(Vec::new(), Arc::default())
        }
    }
}

impl Read for CapturedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.replies.read(buffer)
    }
}

impl Write for CapturedStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if let Some(kind) = self.write_error {
            return Err(kind.into());
        }
        self.requests.lock().unwrap().write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bind_response(id: i64, valid: bool) -> Vec<u8> {
    let (code, message) = if valid { (0, "") } else { (49, "bad credentials") };
    fake::message(id, fake::result_op(0x61, code, "", message), Vec::new())
}

fn search_page(id: i64, dn: &str, cookie: &[u8]) -> Vec<u8> {
    let attribute = ber::seq(&[ber::oct(0x04, b"cn"), ber::tlv(0x31, &ber::oct(0x04, b"Name"))]);
    let entry = ber::tlv(0x64, &ber::cat(&[ber::oct(0x04, dn.as_bytes()), ber::seq(&[attribute])]));
    [
        fake::message(id, entry, Vec::new()),
        fake::message(id, fake::result_op(0x65, 0, "", ""), fake::paging_control(cookie)),
    ].concat()
}

struct TlsPeer {
    tls: rustls::ServerConnection,
    bytes_for_client: Cursor<Vec<u8>>,
    requests: Vec<u8>,
    waits_for_start_tls: bool,
}

impl TlsPeer {
    fn socket(waits_for_start_tls: bool) -> Socket {
        Socket::in_memory(Self {
            tls: rustls::ServerConnection::new(tls::server_config()).unwrap(),
            bytes_for_client: Cursor::new(Vec::new()),
            requests: Vec::new(),
            waits_for_start_tls,
        })
    }

    fn answer_binds(&mut self) -> io::Result<()> {
        if let Err(error) = self.tls.reader().read_to_end(&mut self.requests)
            && error.kind() != io::ErrorKind::WouldBlock
        {
            return Err(error);
        }
        while let Some((message, size)) = ber::parse(&self.requests) {
            let fields = message.kids();
            if fields[1].tag == 0x60 {
                let bind = fields[1].kids();
                let response = bind_response(fields[0].int(), bind[2].content == b"secret");
                self.tls.writer().write_all(&response)?;
            }
            drop(self.requests.drain(..size));
        }
        Ok(())
    }
}

impl Read for TlsPeer {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.bytes_for_client.read(buffer)
    }
}

impl Write for TlsPeer {
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<usize> {
        if self.waits_for_start_tls {
            let (message, size) = ber::parse(bytes).expect("StartTLS sends an LDAP message");
            let fields = message.kids();
            assert_eq!(fields[1].tag, 0x77);
            assert_eq!(fields[1].kids()[0].text(), fake::START_TLS_OID);
            let response = fake::message(fields[0].int(), fake::result_op(0x78, 0, "", ""), Vec::new());
            self.bytes_for_client.get_mut().extend(response);
            self.waits_for_start_tls = false;
            return Ok(size);
        }

        let read = self.tls.read_tls(&mut bytes)?;
        self.tls.process_new_packets().map_err(io::Error::other)?;
        if !self.tls.is_handshaking() {
            self.answer_binds()?;
        }
        while self.tls.wants_write() {
            self.tls.write_tls(self.bytes_for_client.get_mut())?;
        }
        Ok(read)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn start_tls_peer_connection() -> Conn {
    dial_opts_with(
        "ldap://localhost",
        &[],
        |_, _, _| Ok(TlsPeer::socket(true)),
        || unreachable!("the connection starts in plaintext"),
    ).unwrap()
}

mod dial_tcp_tests;
mod ldaps_certificate_tests;
