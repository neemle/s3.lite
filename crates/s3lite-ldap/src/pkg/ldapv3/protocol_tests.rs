use super::super::decode_enc::decode_elem;
use super::super::tls_dial::{handshake_with_timeout, split_url, tls_config_with_roots};
use super::super::transport_tests::CapturedStream;
use super::super::{
    Conn, Control, ControlString, ERROR_FILTER_COMPILE, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE,
    LDAP_RESULT_INVALID_CREDENTIALS, LDAP_RESULT_TIMEOUT, SearchRequest, compile_filter, dial,
    dial_tls, get_ldap_error, is_error_with_code,
};
use s3lite_testkit::ldap_server::{ber, fake};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[path = "response_tests.rs"]
mod response_tests;

struct FailedRead(io::ErrorKind);

impl Read for FailedRead {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(self.0.into())
    }
}

impl Write for FailedRead {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct DelayedReply {
    timed_out: bool,
    stream: CapturedStream,
}

impl Read for DelayedReply {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !std::mem::replace(&mut self.timed_out, true) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.read(buffer)
    }
}

impl Write for DelayedReply {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl DelayedReply {
    fn connect(replies: Vec<u8>) -> Conn {
        Conn::with_test_stream(Self { timed_out: false, stream: CapturedStream::new(replies, Arc::default()) })
    }
}

#[path = "protocol_tests/ldap_encode_tests.rs"]
mod ldap_encode_tests;
#[path = "protocol_tests/ldap_ldaps_tests.rs"]
mod ldap_ldaps_tests;
