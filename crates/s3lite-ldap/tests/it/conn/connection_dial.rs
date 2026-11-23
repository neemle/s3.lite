use crate::fake::*;
use crate::ber::{cat, int, oct, seq, tlv};
use crate::{testdir, tls};
use crate::testdir::{ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::go_ldap;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};
use crate::conn::constants::T5;
use crate::conn::controls_are::{assert_protocol_error, attribute, bind_error_for, closed_port, code_of, dial, msg, scripted, search_all};

#[test]
fn malformed_ldap_messages() {
    let unexpected = go_ldap::ERROR_UNEXPECTED_RESPONSE;
    // only a message id
    assert_protocol_error(&bind_error_for(seq(&[int(0x02, 1)])), unexpected, "ldap: malformed LDAPMessage");
    // the inner element is cut off
    let error = bind_error_for(vec![0x30, 0x03, 0x02, 0x05, 0x01]);
    assert_eq!(error.to_string(), "ber: truncated element");
    // a message id that is not an integer
    let error = bind_error_for(seq(&[oct(0x04, b""), tlv(0x61, &[])]));
    assert_eq!(error.to_string(), "ber: bad integer length 0");
    let error = bind_error_for(seq(&[tlv(0x02, &[1; 9]), tlv(0x61, &[])]));
    assert_eq!(error.to_string(), "ber: bad integer length 9");
    // a multi-byte tag
    let error = bind_error_for(seq(&[int(0x02, 1), tlv(0x61, &[]), tlv(0xa0, &[0x1f, 0x01, 0x00])]));
    assert_eq!(error.to_string(), "ber: multi-byte tags are not supported");
    // a bind response that is not an LDAPResult
    assert_protocol_error(&bind_error_for(msg(1, tlv(0x61, &cat(&[int(0x0a, 0), oct(0x04, b"")])))), unexpected, "ldap: malformed LDAPResult");
    // the wrong operation for a bind
    assert_protocol_error(&bind_error_for(msg(1, result_op(0x65, 0, "", ""))), unexpected, "ldap: unexpected response op 0x65");
    // a result code that is not an integer
    let error = bind_error_for(msg(1, tlv(0x61, &cat(&[oct(0x04, b""), oct(0x04, b""), oct(0x04, b"")]))));
    assert_eq!(error.to_string(), "ber: bad integer length 0");
}

#[test]
fn malformed_search_responses() {
    let one = |frames: Vec<Vec<u8>>| dial(&scripted(frames)).search_entries(&search_all(BASE, "(a=b)", &[]));
    let bad = go_ldap::ERROR_UNEXPECTED_RESPONSE;
    // a bind response where a search response belongs
    let error = one(vec![msg(1, result_op(0x61, 0, "", ""))]).unwrap_err();
    assert_protocol_error(&error, bad, "ldap: unexpected search response op 0x61");
    // an entry without attributes list
    let error = one(vec![msg(1, tlv(0x64, &oct(0x04, b"cn=x")))]).unwrap_err();
    assert_protocol_error(&error, bad, "ldap: malformed SearchResultEntry");
    // attributes that are cut short are skipped, complete ones kept
    let attrs = seq(&[seq(&[oct(0x04, b"lonely")]), seq(&[oct(0x04, b"cn"), tlv(0x31, &oct(0x04, b"v"))])]);
    let res = one(vec![msg(1, tlv(0x64, &cat(&[oct(0x04, b"cn=x"), attrs]))), msg(1, result_op(0x65, 0, "", ""))]).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.entries[0].attributes.len(), 1);
    assert_eq!(attribute(&res.entries[0], "cn"), "v");
    // an entry with a broken attribute encoding
    let error = one(vec![msg(1, tlv(0x64, &cat(&[oct(0x04, b"cn=x"), tlv(0x30, &[0x30, 0x05, 0x04])])))]).unwrap_err();
    assert_eq!(error.to_string(), "ber: truncated element");
    // a reference with a broken element
    let error = one(vec![msg(1, tlv(0x73, &[0x04, 0x09, 0x41]))]).unwrap_err();
    assert_eq!(error.to_string(), "ber: truncated element");
    // a search result done with broken controls
    let error = one(vec![message(1, result_op(0x65, 0, "", ""), tlv(0xa0, &[0x30, 0x04, 0x04]))]).unwrap_err();
    assert_eq!(error.to_string(), "ber: truncated element");
    let error = one(vec![message(1, result_op(0x65, 0, "", ""), tlv(0xa0, &tlv(0x30, &[0x04, 0x05, 0x41])))]).unwrap_err();
    assert_eq!(error.to_string(), "ber: truncated element");
}

#[test]
fn messages_for_other_requests_are_ignored() {
    let srv = Server::plain(|item| {
        vec![
            bind_result(item.id + 100, 49, "somebody else's answer"),
            entry(item.id + 100, "cn=stale", &[]),
            done(item.id + 100, 0, ""),
            bind_result(item.id, 0, ""),
        ]
    });
    let mut conn = dial(&srv);
    conn.bind("cn=x", "pw").expect("the answer with the right id wins");
    let srv = Server::plain(|item| vec![entry(item.id + 7, "cn=stale", &[]), entry(item.id, ALICE, &[]), done(item.id + 7, 32, ""), done(item.id, 0, "")]);
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.entries[0].dn, ALICE);
}

#[test]
fn a_silent_server_times_out() {
    let srv = Server::plain(|_| vec![]);
    let mut value = dial(&srv);
    value.set_timeout(Duration::from_millis(200));
    let test_now = Instant::now();
    let error = value.bind("cn=x", "pw").unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_TIMEOUT, "{}", error);
    assert!(test_now.elapsed() >= Duration::from_millis(150) && test_now.elapsed() < Duration::from_secs(4), "{:?}", test_now.elapsed());
    assert!(!value.is_closing(), "a timeout does not close the connection");
    // a zero timeout means: wait; the answer arrives late but arrives
    let srv = Server::plain(|item| vec![Out::Sleep(Duration::from_millis(300)), bind_result(item.id, 0, "")]);
    let mut value = go_ldap::dial_url(&srv.url(), vec![]).unwrap();
    value.set_timeout(Duration::ZERO);
    value.bind("cn=x", "pw").expect("no timeout set");
}

#[test]
fn a_dropped_connection_is_a_network_error() {
    let srv = Server::plain(|_| vec![Out::Close]);
    let mut conn = dial(&srv);
    let entry = conn.bind("cn=x", "pw").unwrap_err();
    assert_eq!(code_of(&entry), go_ldap::ERROR_NETWORK);
    assert!(entry.to_string().contains("ldap: could not read response"), "{}", entry);

    // the next writes hit the dead socket
    let mut send_error = None;
    for _ in 0..50 {
        if let Err(entry) = conn.bind("cn=x", "pw")
            && entry.to_string().contains("could not send message") {
                send_error = Some(entry);
                break;
            }
        std::thread::sleep(Duration::from_millis(20));
    }
    let entry = send_error.expect("a write to the closed peer fails");
    assert_eq!(code_of(&entry), go_ldap::ERROR_NETWORK);

    // half a header, then the end
    let srv = Server::plain(|_| vec![Out::Frame(vec![0x30]), Out::Close]);
    let entry = dial(&srv).bind("cn=x", "pw").unwrap_err();
    assert!(entry.to_string().contains("could not read response"), "{}", entry);
}

#[test]
fn a_closed_connection_refuses_everything() {
    let srv = Server::dir(testdir::standard());
    let mut conn = dial(&srv);
    conn.bind(SVC_DN, SVC_PW).unwrap();
    assert!(!conn.is_closing());
    conn.close().unwrap();
    assert!(conn.is_closing());
    conn.close().expect("closing twice is fine");
    for item in [
        conn.bind(SVC_DN, SVC_PW).unwrap_err(),
        conn.unauthenticated_bind(SVC_DN).unwrap_err(),
        conn.search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err(),
        conn.search_with_paging(&search_all(BASE, "(a=b)", &[]), 2).unwrap_err(),
        conn.start_tls(tls::client_config()).unwrap_err(),
    ] {
        assert_eq!(code_of(&item), go_ldap::ERROR_NETWORK);
        assert!(item.to_string().ends_with("ldap: connection closed"), "{}", item);
    }
    std::thread::sleep(Duration::from_millis(100));
    let unbinds = srv.requests().iter().filter(|request| matches!(request.op, Op::Unbind)).count();
    assert_eq!(unbinds, 1, "Close says goodbye once");
}

#[test]
fn a_default_connection_is_closed() {
    let mut conn = go_ldap::Conn::default();
    assert!(conn.is_closing());
    assert_eq!(format!("{:?}", conn), "Conn { host: \"\", isTLS: false, open: false }");
    conn.set_timeout(T5);
    assert_eq!(code_of(&conn.bind("a", "b").unwrap_err()), go_ldap::ERROR_NETWORK);
    conn.close().unwrap();
}

#[test]
fn debug_output_names_host_and_state() {
    let srv = Server::dir(testdir::standard());
    let conn = dial(&srv);
    assert_eq!(format!("{:?}", conn), "Conn { host: \"127.0.0.1\", isTLS: false, open: true }");
}

#[test]
fn message_ids_count_up_per_connection() {
    let srv = Server::dir(testdir::standard());
    let mut conn = dial(&srv);
    for _ in 0..40 {
        conn.bind(SVC_DN, SVC_PW).unwrap();
    }
    let ids: Vec<i64> = srv.requests().iter().map(|request| request.id).collect();
    assert_eq!(ids, (1..=40).collect::<Vec<i64>>());
}

// ------------------------------------------------------------------------------------------------
// dialing
// ------------------------------------------------------------------------------------------------

#[test]
fn dial_plain_tcp() {
    let srv = Server::dir(testdir::standard());
    let mut value = go_ldap::dial("tcp", &srv.addr()).unwrap();
    value.set_timeout(T5);
    value.bind(SVC_DN, SVC_PW).unwrap();
    let mut value = go_ldap::dial("tcp4", &format!("[127.0.0.1]:{}", srv.port)).expect("brackets around the host are dropped");
    value.set_timeout(T5);
    value.bind(SVC_DN, SVC_PW).unwrap();

    let error = go_ldap::dial("udp", &srv.addr()).unwrap_err();
    assert_eq!(error.to_string(), "LDAP Result Code 200 \"Network Error\": ldap: unsupported network \"udp\"");
    let error = go_ldap::dial("tcp", "127.0.0.1:notaport").unwrap_err();
    assert_eq!(code_of(&error), go_ldap::ERROR_NETWORK);
    let error = go_ldap::dial("tcp", &format!("127.0.0.1:{}", closed_port())).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR);
    // no port: 389, which nobody serves here (but a host may)
    match go_ldap::dial("tcp", "127.0.0.1") {
        Ok(value) => assert!(!value.is_closing()),
        Err(error) => assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR),
    }
}

#[test]
fn dial_url_rejects_bad_addresses() {
    let cases = [
        ("127.0.0.1:389", "missing scheme"),
        ("http://127.0.0.1", "unsupported URL scheme \"http\""),
        ("ldapi:///var/run/ldapi", "ldapi:// (unix socket) is not supported"),
        ("ldap://[::1", "invalid URL \"ldap://[::1\""),
        ("ldap://:389", "empty host"),
        ("ldap://host:port", "invalid port in URL"),
        ("ldap://host:99999", "invalid port in URL"),
    ];
    for (url, want) in cases {
        let error = go_ldap::dial_url(url, vec![]).unwrap_err();
        assert_eq!(code_of(&error), go_ldap::ERROR_NETWORK, "{}", url);
        assert!(error.to_string().contains(want), "{}: {}", url, error);
    }
    let error = go_ldap::dial_url(&format!("ldap://127.0.0.1:{}", closed_port()), vec![go_ldap::DialOpt::Timeout(T5)]).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR);
    let error = go_ldap::dial_url(&format!("ldap://{}:389", "h".repeat(300)), vec![]).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR, "a name that cannot be resolved: {}", error);
}

#[test]
fn dial_url_accepts_ipv6_literals_and_trailing_slashes() {
    // [::1] may not exist in the sandbox; a refused connection still proves the URL was understood
    let error = go_ldap::dial_url(&format!("ldap://[::1]:{}/", closed_port()), vec![]).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_CONNECT_ERROR, "{}", error);
    let srv = Server::dir(testdir::standard());
    let mut test_dial_url = go_ldap::dial_url(&format!("LDAP://127.0.0.1:{}/", srv.port), vec![]).unwrap();
    test_dial_url.set_timeout(T5);
    test_dial_url.bind(SVC_DN, SVC_PW).unwrap();
}
