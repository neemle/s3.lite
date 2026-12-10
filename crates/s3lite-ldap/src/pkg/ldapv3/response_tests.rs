use super::{ber, fake, CapturedStream, Conn, SearchRequest, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE};
use super::{get_ldap_error, is_error_with_code};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

fn connection_with_reply(reply: Vec<u8>) -> Conn {
    Conn::with_test_stream(CapturedStream::new(reply, Arc::default()))
}

fn user_search() -> SearchRequest {
    SearchRequest { base_dn: "dc=example".into(), filter: "(uid=alice)".into(), ..Default::default() }
}

struct ClosedPeer;

impl Read for ClosedPeer {
    fn read(&mut self, _bytes: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for ClosedPeer {
    fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[path = "response_tests/ldap_bind_tests.rs"]
mod ldap_bind_tests;
#[path = "response_tests/ldap_search_tests.rs"]
mod ldap_search_tests;
