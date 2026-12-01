use super::{Socket, SocketOperations};
use crate::pkg::go_ldap::tls_dial::dial_opts_with;
use crate::pkg::go_ldap::{DialOpt, LDAP_RESULT_CONNECT_ERROR, get_ldap_error};
use s3lite_testkit::ldap_server::tls;
use std::io::{self, Cursor};
use std::time::Duration;

#[test]
fn ldaps_fails_before_handshaking_when_the_socket_rejects_its_read_deadline() {
    let deadline = Duration::from_secs(30);
    let operations = SocketOperations {
        set_read_timeout: |_, timeout| {
            assert_eq!(timeout, Some(Duration::from_secs(30)));
            Err(io::Error::new(io::ErrorKind::InvalidInput, "read deadline rejected"))
        },
        set_write_timeout: |_, _| unreachable!("the read timeout failed"),
        shutdown: |_, _| Ok(()),
    };
    let socket = Socket::new(Cursor::new(Vec::<u8>::new()), operations);

    let error = dial_opts_with(
        "ldaps://localhost",
        &[DialOpt::Timeout(deadline), DialOpt::TLSConfig(tls::client_config())],
        |_, _, _| Ok(socket),
        || unreachable!("the caller supplied a TLS configuration"),
    ).unwrap_err();

    let error = get_ldap_error(&error).unwrap();
    assert_eq!(error.result_code, LDAP_RESULT_CONNECT_ERROR);
    assert_eq!(error.unwrap(), Some("read deadline rejected"));
}
