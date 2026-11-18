//! `go_ldap::Conn` against the fake server: dialing, simple bind, search, paging, controls, StartTLS, ldaps,
//! timeouts and what a misbehaving server can do to the client.
use crate::ber::{cat, int, oct, seq, tlv};
use crate::fake::*;
use crate::testdir::{self, ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use crate::tls;
use s3lite_ldap::pkg::go_ldap as g;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

const T5: Duration = Duration::from_secs(5);

fn dial(srv: &Server) -> g::Conn {
    let mut c = g::dial_url(&srv.url(), vec![g::DialOpt::Timeout(T5)]).expect("dial");
    c.set_timeout(T5);
    c
}

/// The first value of the named attribute of an entry, "" when it has none.
fn attribute(entry: &g::Entry, name: &str) -> String {
    entry.attributes.iter().find(|candidate| candidate.name == name).and_then(|found| found.values.first().cloned()).unwrap_or_default()
}

fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn search_all(base: &str, filter: &str, attrs: &[&str]) -> g::SearchRequest {
    g::SearchRequest {
        base_dn: base.into(),
        scope: g::SCOPE_WHOLE_SUBTREE,
        filter: filter.into(),
        attributes: attrs.iter().map(std::string::ToString::to_string).collect(),
        ..Default::default()
    }
}

fn code_of(e: &anyhow::Error) -> u16 {
    g::get_ldap_error(e).unwrap_or_else(|| panic!("not an LDAP error: {}", e)).result_code
}

// A server that answers the first request with fixed frames and then closes (or keeps) the connection.
fn scripted(frames: Vec<Vec<u8>>) -> Server {
    let mut frames = Some(frames);
    Server::plain(move |_| frames.take().unwrap_or_default().into_iter().map(Out::Frame).collect())
}

fn msg(id: i64, op: Vec<u8>) -> Vec<u8> {
    message(id, op, vec![])
}

// A control the client cannot send (it is no ControlString): it is skipped.
struct Opaque;
impl g::Control for Opaque {
    fn get_control_type(&self) -> String {
        "9.9.9".into()
    }
}

// ------------------------------------------------------------------------------------------------
// bind and search
// ------------------------------------------------------------------------------------------------

#[test]
fn bind_sends_the_credentials_and_reports_the_result() {
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    c.bind(SVC_DN, SVC_PW).expect("valid credentials");
    c.bind(ALICE, "alicepw").expect("second bind on the same connection");
    let e = c.bind(ALICE, "wrong").unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_INVALID_CREDENTIALS);
    assert_eq!(e.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");
    assert_eq!(srv.binds(), vec![(SVC_DN.into(), SVC_PW.into()), (ALICE.into(), "alicepw".into()), (ALICE.into(), "wrong".into())]);
    let ids: Vec<i64> = srv.requests().iter().map(|r| r.id).collect();
    assert_eq!(ids, vec![1, 2, 3], "message ids count up from 1");
}

#[test]
fn empty_password_is_rejected_locally_and_unauthenticated_bind_is_explicit() {
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    let e = c.bind(SVC_DN, "").unwrap_err();
    assert_eq!(code_of(&e), g::ERROR_EMPTY_PASSWORD);
    assert!(srv.requests().is_empty(), "nothing is sent for an empty password");
    c.unauthenticated_bind(SVC_DN).expect("the server accepts it");
    assert_eq!(srv.binds(), vec![(SVC_DN.to_string(), String::new())]);

    let mut refusing = testdir::standard();
    refusing.unauth_bind_code = Some(g::LDAP_RESULT_UNWILLING_TO_PERFORM as i64);
    let srv = Server::dir(refusing);
    let e = dial(&srv).unauthenticated_bind(SVC_DN).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_UNWILLING_TO_PERFORM);
}

#[test]
fn search_errors_carry_the_result_code() {
    let directory = testdir::standard().fail_search(PEOPLE, 2, 32).fail_search(BASE, 2, 53);
    let srv = Server::dir(directory);
    let mut c = dial(&srv);
    let e = c.search_entries(&search_all(PEOPLE, "(uid=*)", &[])).unwrap_err();
    assert!(g::is_error_with_code(&e, g::LDAP_RESULT_NO_SUCH_OBJECT), "{}", e);
    let e = c.search_entries(&search_all(BASE, "(uid=*)", &[])).unwrap_err();
    assert!(g::is_error_with_code(&e, g::LDAP_RESULT_UNWILLING_TO_PERFORM));
    assert_eq!(e.to_string(), "LDAP Result Code 53 \"Unwilling To Perform\": search failed");
    // a malformed filter never reaches the wire
    let before = srv.requests().len();
    let e = c.search_entries(&search_all(BASE, "uid=x", &[])).unwrap_err();
    assert!(g::is_error_with_code(&e, g::ERROR_FILTER_COMPILE));
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn controls_are_sent_and_response_controls_are_returned() {
    let srv = Server::plain(|r| match &r.op {
        Op::Search { .. } => vec![Out::Frame(message(r.id, result_op(0x65, 0, "", ""), paging_control(b"cookie")))],
        _ => vec![],
    });
    let mut c = dial(&srv);
    let ctl: Vec<Box<dyn g::Control>> = vec![
        Box::new(g::ControlString { control_type: "1.2.3.4".into(), criticality: true, control_value: "payload".into() }),
        Box::new(Opaque),
        Box::new(g::ControlString { control_type: "1.2.3.5".into(), criticality: false, control_value: String::new() }),
    ];
    let request = g::SearchRequest { base_dn: BASE.into(), scope: 2, filter: "(a=b)".into(), controls: ctl, ..Default::default() };
    let res = c.search_entries(&request).unwrap();
    let sent = &srv.requests()[0].controls;
    assert_eq!(sent.len(), 2, "the opaque control between them is not sent");
    assert_eq!((sent[0].oid.as_str(), sent[0].critical, sent[0].value.as_slice()), ("1.2.3.4", true, &b"payload"[..]));
    assert_eq!((sent[1].oid.as_str(), sent[1].critical, sent[1].value.len()), ("1.2.3.5", false, 0));
    assert_eq!(res.controls.len(), 1);
    assert_eq!(res.controls[0].get_control_type(), g::CONTROL_TYPE_PAGING);
    let cs = res.controls[0].as_control_string().unwrap();
    assert!(!cs.criticality);
    assert_eq!(cs.control_value.as_bytes(), seq(&[int(0x02, 0), oct(0x04, b"cookie")]).as_slice());
    let dbg = format!("{:?}", res);
    assert_eq!(dbg, format!("SearchResult {{ Entries: [], Referrals: [], Controls: [{:?}] }}", g::CONTROL_TYPE_PAGING));
}

#[test]
fn response_controls_are_decoded_leniently() {
    let ctls = tlv(
        0xa0,
        &cat(&[
            seq(&[]),                                                                                                    // empty control: skipped
            seq(&[oct(0x04, b"1.1.1"), crate::ber::boolean(true), oct(0x04, b"v")]),                                     // critical with value
            seq(&[oct(0x04, b"2.2.2"), tlv(0x01, &[0x00]), tlv(0x05, &[])]),                                             // not critical, unknown element
            seq(&[oct(0x04, b"3.3.3")]),                                                                                 // OID only
            seq(&[oct(0x04, b"4.4.4"), tlv(0x01, &[])]),                                                                 // boolean without content
        ]),
    );
    let srv = Server::plain(move |r| vec![Out::Frame(message(r.id, result_op(0x65, 0, "", ""), ctls.clone()))]);
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    let got: Vec<(String, bool, String)> = res.controls.iter().map(|c| c.as_control_string().unwrap()).map(|c| (c.control_type.clone(), c.criticality, c.control_value.clone())).collect();
    assert_eq!(
        got,
        vec![("1.1.1".to_string(), true, "v".to_string()), ("2.2.2".to_string(), false, String::new()), ("3.3.3".to_string(), false, String::new()), ("4.4.4".to_string(), false, String::new())]
    );
}

#[test]
fn paging_walks_every_page() {
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    let request = search_all(PEOPLE, "(objectClass=inetOrgPerson)", &["uid"]);
    let res = c.search_with_paging(&request, 2).unwrap();
    let uids: Vec<String> = res.entries.iter().map(|entry| attribute(entry, "uid")).collect();
    assert_eq!(uids, vec!["alice", "bob", "carol", "dave", "erin"]);

    let reqs = srv.requests();
    assert_eq!(reqs.len(), 3, "5 entries in pages of 2");
    let mut cookies = Vec::new();
    for r in &reqs {
        let ctl = r.controls.iter().find(|c| c.oid == PAGING_OID).expect("paging control");
        assert!(!ctl.critical);
        let (v, _) = crate::ber::parse(&ctl.value).unwrap();
        let k = v.kids();
        assert_eq!(k[0].int(), 2, "page size");
        cookies.push(k[1].text());
    }
    assert_eq!(cookies, vec!["", "2", "4"], "each request hands back the server's cookie");
}

#[test]
fn paging_stops_on_an_exact_multiple_and_on_odd_controls() {
    let srv = Server::dir(testdir::standard());
    let res = dial(&srv).search_with_paging(&search_all(PEOPLE, "(uid=*)", &["uid"]), 5).unwrap();
    assert_eq!(res.entries.len(), 5);
    assert_eq!(srv.requests().len(), 1);

    // the server answers with a paging control that lacks the cookie, and with another control first
    let value = seq(&[int(0x02, 0)]);
    let other = seq(&[oct(0x04, b"9.9.9"), oct(0x04, b"x")]);
    let paging = seq(&[oct(0x04, PAGING_OID.as_bytes()), oct(0x04, &value)]);
    let srv = Server::plain(move |r| vec![Out::Frame(message(r.id, result_op(0x65, 0, "", ""), tlv(0xa0, &cat(&[other.clone(), paging.clone()]))))]);
    let res = dial(&srv).search_with_paging(&search_all(BASE, "(a=b)", &[]), 10).unwrap();
    assert!(res.entries.is_empty());
    assert_eq!(srv.requests().len(), 1, "no usable cookie ends the walk");

    // an undecodable paging value is an error
    let bad = seq(&[oct(0x04, PAGING_OID.as_bytes()), oct(0x04, &[0x30])]);
    let srv = Server::plain(move |r| vec![Out::Frame(message(r.id, result_op(0x65, 0, "", ""), tlv(0xa0, &bad)))]);
    let e = dial(&srv).search_with_paging(&search_all(BASE, "(a=b)", &[]), 10).unwrap_err();
    assert_eq!(e.to_string(), "ber: short buffer");
}

#[test]
fn paging_reports_a_failing_page() {
    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 11));
    let e = dial(&srv).search_with_paging(&search_all(PEOPLE, "(uid=*)", &[]), 2).unwrap_err();
    assert!(g::is_error_with_code(&e, g::LDAP_RESULT_ADMIN_LIMIT_EXCEEDED), "{}", e);
}

#[test]
fn referrals_are_collected() {
    let reference = |id| msg(id, tlv(0x73, &cat(&[oct(0x04, b"ldap://other/dc=x"), oct(0x04, b"ldap://third/dc=y")])));
    let srv = Server::plain(move |r| {
        vec![
            entry(r.id, ALICE, &[("uid", vec!["alice"])]),
            Out::Frame(reference(r.id)),
            Out::Frame(msg(r.id, tlv(0x65, &cat(&[int(0x0a, 0), oct(0x04, b""), oct(0x04, b""), tlv(0x87, b"credentials"), tlv(0xa3, &oct(0x04, b"ldap://fourth/"))])))),
        ]
    });
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.referrals, vec!["ldap://other/dc=x", "ldap://third/dc=y"], "search references are kept, a referral list on a success is not an error");

    // a referral result code is an error that reports the matched DN and keeps the server's text
    let srv = Server::plain(|r| {
        let referral = tlv(0xa3, &oct(0x04, b"ldap://elsewhere/"));
        vec![Out::Frame(msg(r.id, tlv(0x65, &cat(&[int(0x0a, 10), oct(0x04, b"dc=example"), oct(0x04, b"try elsewhere"), referral]))))]
    });
    let e = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    let le = g::get_ldap_error(&e).unwrap();
    assert_eq!((le.result_code, le.matched_dn.as_str(), le.unwrap()), (g::LDAP_RESULT_REFERRAL, "dc=example", Some("try elsewhere")));
}

#[test]
fn an_empty_diagnostic_message_falls_back_to_the_code_name() {
    let srv = Server::plain(|r| vec![done(r.id, 50, "")]);
    let e = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    assert_eq!(e.to_string(), "LDAP Result Code 50 \"Insufficient Access Rights\": Insufficient Access Rights");
    let srv = Server::plain(|r| vec![done(r.id, 999, "")]);
    let e = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    assert_eq!(e.to_string(), "LDAP Result Code 999 \"\": ");
}

// ------------------------------------------------------------------------------------------------
// protocol violations by the server
// ------------------------------------------------------------------------------------------------

fn bind_error_for(frame: Vec<u8>) -> anyhow::Error {
    let server = scripted(vec![frame]);
    dial(&server).bind("cn=x", "pw").unwrap_err()
}

fn assert_protocol_error(e: &anyhow::Error, code: u16, text: &str) {
    assert_eq!(code_of(e), code, "{}", e);
    assert!(e.to_string().ends_with(text), "{:?} should end with {:?}", e.to_string(), text);
}

#[test]
fn garbage_instead_of_an_ldap_message() {
    let unexpected = g::ERROR_UNEXPECTED_RESPONSE;
    assert_protocol_error(&bind_error_for(vec![0x04, 0x00]), unexpected, "ldap: unexpected response tag 0x04");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x80]), unexpected, "ldap: unsupported BER length");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x85, 0, 0, 0, 0, 1]), unexpected, "ldap: unsupported BER length");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x84, 0x04, 0x00, 0x00, 0x01]), unexpected, "ldap: response too large");
}

#[test]
fn malformed_ldap_messages() {
    let unexpected = g::ERROR_UNEXPECTED_RESPONSE;
    // only a message id
    assert_protocol_error(&bind_error_for(seq(&[int(0x02, 1)])), unexpected, "ldap: malformed LDAPMessage");
    // the inner element is cut off
    let e = bind_error_for(vec![0x30, 0x03, 0x02, 0x05, 0x01]);
    assert_eq!(e.to_string(), "ber: truncated element");
    // a message id that is not an integer
    let e = bind_error_for(seq(&[oct(0x04, b""), tlv(0x61, &[])]));
    assert_eq!(e.to_string(), "ber: bad integer length 0");
    let e = bind_error_for(seq(&[tlv(0x02, &[1; 9]), tlv(0x61, &[])]));
    assert_eq!(e.to_string(), "ber: bad integer length 9");
    // a multi-byte tag
    let e = bind_error_for(seq(&[int(0x02, 1), tlv(0x61, &[]), tlv(0xa0, &[0x1f, 0x01, 0x00])]));
    assert_eq!(e.to_string(), "ber: multi-byte tags are not supported");
    // a bind response that is not an LDAPResult
    assert_protocol_error(&bind_error_for(msg(1, tlv(0x61, &cat(&[int(0x0a, 0), oct(0x04, b"")])))), unexpected, "ldap: malformed LDAPResult");
    // the wrong operation for a bind
    assert_protocol_error(&bind_error_for(msg(1, result_op(0x65, 0, "", ""))), unexpected, "ldap: unexpected response op 0x65");
    // a result code that is not an integer
    let e = bind_error_for(msg(1, tlv(0x61, &cat(&[oct(0x04, b""), oct(0x04, b""), oct(0x04, b"")]))));
    assert_eq!(e.to_string(), "ber: bad integer length 0");
}

#[test]
fn malformed_search_responses() {
    let one = |frames: Vec<Vec<u8>>| dial(&scripted(frames)).search_entries(&search_all(BASE, "(a=b)", &[]));
    let bad = g::ERROR_UNEXPECTED_RESPONSE;
    // a bind response where a search response belongs
    let e = one(vec![msg(1, result_op(0x61, 0, "", ""))]).unwrap_err();
    assert_protocol_error(&e, bad, "ldap: unexpected search response op 0x61");
    // an entry without attributes list
    let e = one(vec![msg(1, tlv(0x64, &oct(0x04, b"cn=x")))]).unwrap_err();
    assert_protocol_error(&e, bad, "ldap: malformed SearchResultEntry");
    // attributes that are cut short are skipped, complete ones kept
    let attrs = seq(&[seq(&[oct(0x04, b"lonely")]), seq(&[oct(0x04, b"cn"), tlv(0x31, &oct(0x04, b"v"))])]);
    let res = one(vec![msg(1, tlv(0x64, &cat(&[oct(0x04, b"cn=x"), attrs]))), msg(1, result_op(0x65, 0, "", ""))]).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.entries[0].attributes.len(), 1);
    assert_eq!(attribute(&res.entries[0], "cn"), "v");
    // an entry with a broken attribute encoding
    let e = one(vec![msg(1, tlv(0x64, &cat(&[oct(0x04, b"cn=x"), tlv(0x30, &[0x30, 0x05, 0x04])])))]).unwrap_err();
    assert_eq!(e.to_string(), "ber: truncated element");
    // a reference with a broken element
    let e = one(vec![msg(1, tlv(0x73, &[0x04, 0x09, 0x41]))]).unwrap_err();
    assert_eq!(e.to_string(), "ber: truncated element");
    // a search result done with broken controls
    let e = one(vec![message(1, result_op(0x65, 0, "", ""), tlv(0xa0, &[0x30, 0x04, 0x04]))]).unwrap_err();
    assert_eq!(e.to_string(), "ber: truncated element");
    let e = one(vec![message(1, result_op(0x65, 0, "", ""), tlv(0xa0, &tlv(0x30, &[0x04, 0x05, 0x41])))]).unwrap_err();
    assert_eq!(e.to_string(), "ber: truncated element");
}

#[test]
fn messages_for_other_requests_are_ignored() {
    let srv = Server::plain(|r| {
        vec![
            bind_result(r.id + 100, 49, "somebody else's answer"),
            entry(r.id + 100, "cn=stale", &[]),
            done(r.id + 100, 0, ""),
            bind_result(r.id, 0, ""),
        ]
    });
    let mut c = dial(&srv);
    c.bind("cn=x", "pw").expect("the answer with the right id wins");
    let srv = Server::plain(|r| vec![entry(r.id + 7, "cn=stale", &[]), entry(r.id, ALICE, &[]), done(r.id + 7, 32, ""), done(r.id, 0, "")]);
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.entries[0].dn, ALICE);
}

#[test]
fn a_silent_server_times_out() {
    let srv = Server::plain(|_| vec![]);
    let mut c = dial(&srv);
    c.set_timeout(Duration::from_millis(200));
    let t = Instant::now();
    let e = c.bind("cn=x", "pw").unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_TIMEOUT, "{}", e);
    assert!(t.elapsed() >= Duration::from_millis(150) && t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
    assert!(!c.is_closing(), "a timeout does not close the connection");
    // a zero timeout means: wait; the answer arrives late but arrives
    let srv = Server::plain(|r| vec![Out::Sleep(Duration::from_millis(300)), bind_result(r.id, 0, "")]);
    let mut c = g::dial_url(&srv.url(), vec![]).unwrap();
    c.set_timeout(Duration::ZERO);
    c.bind("cn=x", "pw").expect("no timeout set");
}

#[test]
fn a_dropped_connection_is_a_network_error() {
    let srv = Server::plain(|_| vec![Out::Close]);
    let mut c = dial(&srv);
    let e = c.bind("cn=x", "pw").unwrap_err();
    assert_eq!(code_of(&e), g::ERROR_NETWORK);
    assert!(e.to_string().contains("ldap: could not read response"), "{}", e);

    // the next writes hit the dead socket
    let mut send_error = None;
    for _ in 0..50 {
        if let Err(e) = c.bind("cn=x", "pw")
            && e.to_string().contains("could not send message") {
                send_error = Some(e);
                break;
            }
        std::thread::sleep(Duration::from_millis(20));
    }
    let e = send_error.expect("a write to the closed peer fails");
    assert_eq!(code_of(&e), g::ERROR_NETWORK);

    // half a header, then the end
    let srv = Server::plain(|_| vec![Out::Frame(vec![0x30]), Out::Close]);
    let e = dial(&srv).bind("cn=x", "pw").unwrap_err();
    assert!(e.to_string().contains("could not read response"), "{}", e);
}

#[test]
fn a_closed_connection_refuses_everything() {
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    c.bind(SVC_DN, SVC_PW).unwrap();
    assert!(!c.is_closing());
    c.close().unwrap();
    assert!(c.is_closing());
    c.close().expect("closing twice is fine");
    for e in [
        c.bind(SVC_DN, SVC_PW).unwrap_err(),
        c.unauthenticated_bind(SVC_DN).unwrap_err(),
        c.search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err(),
        c.search_with_paging(&search_all(BASE, "(a=b)", &[]), 2).unwrap_err(),
        c.start_tls(tls::client_config()).unwrap_err(),
    ] {
        assert_eq!(code_of(&e), g::ERROR_NETWORK);
        assert!(e.to_string().ends_with("ldap: connection closed"), "{}", e);
    }
    std::thread::sleep(Duration::from_millis(100));
    let unbinds = srv.requests().iter().filter(|r| matches!(r.op, Op::Unbind)).count();
    assert_eq!(unbinds, 1, "Close says goodbye once");
}

#[test]
fn a_default_connection_is_closed() {
    let mut c = g::Conn::default();
    assert!(c.is_closing());
    assert_eq!(format!("{:?}", c), "Conn { host: \"\", isTLS: false, open: false }");
    c.set_timeout(T5);
    assert_eq!(code_of(&c.bind("a", "b").unwrap_err()), g::ERROR_NETWORK);
    c.close().unwrap();
}

#[test]
fn debug_output_names_host_and_state() {
    let srv = Server::dir(testdir::standard());
    let c = dial(&srv);
    assert_eq!(format!("{:?}", c), "Conn { host: \"127.0.0.1\", isTLS: false, open: true }");
}

#[test]
fn message_ids_count_up_per_connection() {
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    for _ in 0..40 {
        c.bind(SVC_DN, SVC_PW).unwrap();
    }
    let ids: Vec<i64> = srv.requests().iter().map(|r| r.id).collect();
    assert_eq!(ids, (1..=40).collect::<Vec<i64>>());
}

// ------------------------------------------------------------------------------------------------
// dialing
// ------------------------------------------------------------------------------------------------

#[test]
fn dial_plain_tcp() {
    let srv = Server::dir(testdir::standard());
    let mut c = g::dial("tcp", &srv.addr()).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
    let mut c = g::dial("tcp4", &format!("[127.0.0.1]:{}", srv.port)).expect("brackets around the host are dropped");
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();

    let e = g::dial("udp", &srv.addr()).unwrap_err();
    assert_eq!(e.to_string(), "LDAP Result Code 200 \"Network Error\": ldap: unsupported network \"udp\"");
    let e = g::dial("tcp", "127.0.0.1:notaport").unwrap_err();
    assert_eq!(code_of(&e), g::ERROR_NETWORK);
    let e = g::dial("tcp", &format!("127.0.0.1:{}", closed_port())).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR);
    // no port: 389, which nobody serves here (but a host may)
    match g::dial("tcp", "127.0.0.1") {
        Ok(c) => assert!(!c.is_closing()),
        Err(e) => assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR),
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
        let e = g::dial_url(url, vec![]).unwrap_err();
        assert_eq!(code_of(&e), g::ERROR_NETWORK, "{}", url);
        assert!(e.to_string().contains(want), "{}: {}", url, e);
    }
    let e = g::dial_url(&format!("ldap://127.0.0.1:{}", closed_port()), vec![g::DialOpt::Timeout(T5)]).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR);
    let e = g::dial_url(&format!("ldap://{}:389", "h".repeat(300)), vec![]).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR, "a name that cannot be resolved: {}", e);
}

#[test]
fn dial_url_accepts_ipv6_literals_and_trailing_slashes() {
    // [::1] may not exist in the sandbox; a refused connection still proves the URL was understood
    let e = g::dial_url(&format!("ldap://[::1]:{}/", closed_port()), vec![]).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR, "{}", e);
    let srv = Server::dir(testdir::standard());
    let mut c = g::dial_url(&format!("LDAP://127.0.0.1:{}/", srv.port), vec![]).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn ldaps_with_a_trusted_certificate() {
    let srv = Server::dir_ldaps(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let mut c = g::dial_url(&url, vec![g::DialOpt::TLSConfig(tls::client_config()), g::DialOpt::Timeout(T5)]).expect("trusted CA");
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
    let res = c.search_entries(&search_all(PEOPLE, "(uid=alice)", &["cn"])).unwrap();
    assert_eq!(attribute(&res.entries[0], "cn"), "Alice A");
    let e = c.start_tls(tls::client_config()).unwrap_err();
    assert!(e.to_string().ends_with("ldap: already encrypted"), "{}", e);
    c.close().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(srv.requests().iter().any(|r| matches!(r.op, Op::Unbind)), "the unbind travels inside the TLS session");

    // DialTLS: same, with the host:port form
    let mut c = g::dial_tls("tcp", &format!("127.0.0.1:{}", srv.port), tls::client_config()).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
    let mut c = g::dial_tls("tcp", &format!("[127.0.0.1]:{}", srv.port), tls::client_config()).unwrap();
    c.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn ldaps_with_an_untrusted_certificate() {
    let srv = Server::dir_ldaps(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    let e = g::dial_url(&url, vec![g::DialOpt::TLSConfig(Arc::new(empty.clone()))]).unwrap_err();
    assert_eq!(code_of(&e), g::ERROR_NETWORK);
    assert!(e.to_string().contains("TLS handshake failed"), "{}", e);
    // without any TLS option the system trust store decides, and it does not know the test CA
    let e = g::dial_url(&url, vec![]).unwrap_err();
    assert!(e.to_string().contains("TLS handshake failed"), "{}", e);
    let e = g::dial_tls("tcp", &format!("127.0.0.1:{}", srv.port), Arc::new(empty)).unwrap_err();
    assert!(e.to_string().contains("TLS handshake failed"), "{}", e);
    // skipping verification works, even when a strict config is also given
    let mut c = g::dial_url(&url, vec![g::DialOpt::InsecureSkipVerify(true), g::DialOpt::Timeout(T5)]).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
    let mut c = g::dial_url(&url, vec![g::DialOpt::TLSConfig(tls::client_config()), g::DialOpt::InsecureSkipVerify(true)]).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn dial_tls_rejects_bad_arguments() {
    let e = g::dial_tls("udp", "127.0.0.1:636", tls::client_config()).unwrap_err();
    assert!(e.to_string().ends_with("ldap: unsupported network \"udp\""), "{}", e);
    let e = g::dial_tls("tcp", "127.0.0.1:abc", tls::client_config()).unwrap_err();
    assert_eq!(code_of(&e), g::ERROR_NETWORK);
    let e = g::dial_tls("tcp", &format!("127.0.0.1:{}", closed_port()), tls::client_config()).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR);
    // no port: 636
    match g::dial_tls("tcp", "127.0.0.1", tls::client_config()) {
        Ok(c) => assert!(!c.is_closing()),
        Err(e) => assert!(g::is_error_any_of(&e, &[g::LDAP_RESULT_CONNECT_ERROR, g::ERROR_NETWORK]), "{}", e),
    }
    // a name that cannot be resolved
    let e = g::dial_tls("tcp", &format!("{}:636", "h".repeat(300)), tls::client_config()).unwrap_err();
    assert_eq!(code_of(&e), g::LDAP_RESULT_CONNECT_ERROR);
}

// ------------------------------------------------------------------------------------------------
// StartTLS
// ------------------------------------------------------------------------------------------------

#[test]
fn start_tls_upgrades_the_connection() {
    let srv = Server::dir_starttls(testdir::standard());
    let mut c = dial(&srv);
    c.start_tls(tls::client_config()).expect("trusted CA, SAN 127.0.0.1");
    c.bind(SVC_DN, SVC_PW).unwrap();
    let res = c.search_entries(&search_all(PEOPLE, "(uid=bob)", &["cn"])).unwrap();
    assert_eq!(attribute(&res.entries[0], "cn"), "Bob B");
    let e = c.start_tls(tls::client_config()).unwrap_err();
    assert!(e.to_string().ends_with("ldap: already encrypted"), "{}", e);
    c.close().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let ops: Vec<String> = srv
        .requests()
        .iter()
        .map(|r| match &r.op {
            Op::Extended { oid } => format!("ext {}", oid),
            Op::Bind { .. } => "bind".into(),
            Op::Search { .. } => "search".into(),
            Op::Unbind => "unbind".into(),
            Op::Other(t) => format!("other {}", t),
        })
        .collect();
    assert_eq!(ops, vec![format!("ext {}", START_TLS_OID), "bind".into(), "search".into(), "unbind".into()]);
}

#[test]
fn start_tls_fails_cleanly() {
    // the server does not support it: the connection stays usable in plain text
    let srv = Server::dir(testdir::standard());
    let mut c = dial(&srv);
    let e = c.start_tls(tls::client_config()).unwrap_err();
    assert_eq!(code_of(&e), 2, "protocol error from the server: {}", e);
    c.bind(SVC_DN, SVC_PW).expect("still plain and usable");

    // the server says yes but the certificate is not trusted
    let srv = Server::dir_starttls(testdir::standard());
    let mut c = dial(&srv);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    let e = c.start_tls(Arc::new(empty)).unwrap_err();
    assert!(e.to_string().contains("TLS handshake failed"), "{}", e);
    assert!(c.bind(SVC_DN, SVC_PW).is_err(), "the connection is unusable after a failed handshake");

    // a dial that asked to skip verification keeps doing so for StartTLS
    let srv = Server::dir_starttls(testdir::standard());
    let mut c = g::dial_url(&srv.url(), vec![g::DialOpt::InsecureSkipVerify(true), g::DialOpt::Timeout(T5)]).unwrap();
    c.set_timeout(T5);
    let empty = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    c.start_tls(Arc::new(empty)).expect("the strict config is ignored");
    c.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn start_tls_answered_with_the_wrong_operation() {
    let srv = Server::plain(|r| vec![bind_result(r.id, 0, "")]);
    let e = dial(&srv).start_tls(tls::client_config()).unwrap_err();
    assert_protocol_error(&e, g::ERROR_UNEXPECTED_RESPONSE, "ldap: unexpected response op 0x61");
}

#[test]
fn ldaps_over_tls12() {
    // the certificate verifier of the "skip verification" mode also checks TLS 1.2 handshake signatures
    let srv = Server::dir_ldaps_tls12(testdir::standard());
    let url = format!("ldaps://127.0.0.1:{}", srv.port);
    let mut c = g::dial_url(&url, vec![g::DialOpt::InsecureSkipVerify(true), g::DialOpt::Timeout(T5)]).unwrap();
    c.set_timeout(T5);
    c.bind(SVC_DN, SVC_PW).unwrap();
    let mut c = g::dial_url(&url, vec![g::DialOpt::TLSConfig(tls::client_config())]).expect("verified with the test CA");
    c.set_timeout(T5);
    c.bind(ALICE, "alicepw").unwrap();
}
