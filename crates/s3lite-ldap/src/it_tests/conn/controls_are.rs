use crate::it_tests::fake::*;
use crate::it_tests::ber::{cat, int, oct, seq, tlv};
use crate::it_tests::testdir;
use crate::it_tests::testdir::{ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use crate::pkg::go_ldap;
use std::net::TcpListener;
use crate::it_tests::conn::constants::T5;
use crate::it_tests::conn::opaque::Opaque;

pub(super) fn dial(srv: &Server) -> go_ldap::Conn {
    let mut test_dial_url = go_ldap::dial_url(&srv.url(), vec![go_ldap::DialOpt::Timeout(T5)]).expect("dial");
    test_dial_url.set_timeout(T5);
    test_dial_url
}

/// The first value of the named attribute of an entry, "" when it has none.
pub(super) fn attribute(entry: &go_ldap::Entry, name: &str) -> String {
    entry.attributes.iter().find(|candidate| candidate.name == name).and_then(|found| found.values.first().cloned()).unwrap_or_default()
}

pub(super) fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

pub(super) fn search_all(base: &str, filter: &str, attrs: &[&str]) -> go_ldap::SearchRequest {
    go_ldap::SearchRequest {
        base_dn: base.into(),
        scope: go_ldap::SCOPE_WHOLE_SUBTREE,
        filter: filter.into(),
        attributes: attrs.iter().map(std::string::ToString::to_string).collect(),
        ..Default::default()
    }
}

pub(super) fn code_of(error: &anyhow::Error) -> u16 {
    go_ldap::get_ldap_error(error).unwrap_or_else(|| panic!("not an LDAP error: {}", error)).result_code
}

// A server that answers the first request with fixed frames and then closes (or keeps) the connection.
pub(super) fn scripted(frames: Vec<Vec<u8>>) -> Server {
    let mut frames = Some(frames);
    Server::plain(move |_| frames.take().unwrap_or_default().into_iter().map(Out::Frame).collect())
}

pub(super) fn msg(id: i64, op: Vec<u8>) -> Vec<u8> {
    message(id, op, vec![])
}

// ------------------------------------------------------------------------------------------------
// bind and search
// ------------------------------------------------------------------------------------------------

#[test]
fn bind_sends_the_credentials_and_reports_the_result() {
    let srv = Server::dir(testdir::standard());
    let mut conn = dial(&srv);
    conn.bind(SVC_DN, SVC_PW).expect("valid credentials");
    conn.bind(ALICE, "alicepw").expect("second bind on the same connection");
    let error = conn.bind(ALICE, "wrong").unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_INVALID_CREDENTIALS);
    assert_eq!(error.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");
    assert_eq!(srv.binds(), vec![(SVC_DN.into(), SVC_PW.into()), (ALICE.into(), "alicepw".into()), (ALICE.into(), "wrong".into())]);
    let ids: Vec<i64> = srv.requests().iter().map(|request| request.id).collect();
    assert_eq!(ids, vec![1, 2, 3], "message ids count up from 1");
}

#[test]
fn empty_password_is_rejected_locally_and_unauthenticated_bind_is_explicit() {
    let srv = Server::dir(testdir::standard());
    let mut conn = dial(&srv);
    let error = conn.bind(SVC_DN, "").unwrap_err();
    assert_eq!(code_of(&error), go_ldap::ERROR_EMPTY_PASSWORD);
    assert!(srv.requests().is_empty(), "nothing is sent for an empty password");
    conn.unauthenticated_bind(SVC_DN).expect("the server accepts it");
    assert_eq!(srv.binds(), vec![(SVC_DN.to_string(), String::new())]);

    let mut refusing = testdir::standard();
    refusing.unauth_bind_code = Some(go_ldap::LDAP_RESULT_UNWILLING_TO_PERFORM as i64);
    let srv = Server::dir(refusing);
    let error = dial(&srv).unauthenticated_bind(SVC_DN).unwrap_err();
    assert_eq!(code_of(&error), go_ldap::LDAP_RESULT_UNWILLING_TO_PERFORM);
}

#[test]
fn search_errors_carry_the_result_code() {
    let directory = testdir::standard().fail_search(PEOPLE, 2, 32).fail_search(BASE, 2, 53);
    let srv = Server::dir(directory);
    let mut conn = dial(&srv);
    let error = conn.search_entries(&search_all(PEOPLE, "(uid=*)", &[])).unwrap_err();
    assert!(go_ldap::is_error_with_code(&error, go_ldap::LDAP_RESULT_NO_SUCH_OBJECT), "{}", error);
    let error = conn.search_entries(&search_all(BASE, "(uid=*)", &[])).unwrap_err();
    assert!(go_ldap::is_error_with_code(&error, go_ldap::LDAP_RESULT_UNWILLING_TO_PERFORM));
    assert_eq!(error.to_string(), "LDAP Result Code 53 \"Unwilling To Perform\": search failed");
    // a malformed filter never reaches the wire
    let before = srv.requests().len();
    let error = conn.search_entries(&search_all(BASE, "uid=x", &[])).unwrap_err();
    assert!(go_ldap::is_error_with_code(&error, go_ldap::ERROR_FILTER_COMPILE));
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn controls_are_sent_and_response_controls_are_returned() {
    let srv = Server::plain(|item| match &item.op {
        Op::Search { .. } => vec![Out::Frame(message(item.id, result_op(0x65, 0, "", ""), paging_control(b"cookie")))],
        _ => vec![],
    });
    let mut conn = dial(&srv);
    let ctl: Vec<Box<dyn go_ldap::Control>> = vec![
        Box::new(go_ldap::ControlString { control_type: "1.2.3.4".into(), criticality: true, control_value: "payload".into() }),
        Box::new(Opaque),
        Box::new(go_ldap::ControlString { control_type: "1.2.3.5".into(), criticality: false, control_value: String::new() }),
    ];
    let request = go_ldap::SearchRequest { base_dn: BASE.into(), scope: 2, filter: "(a=b)".into(), controls: ctl, ..Default::default() };
    let res = conn.search_entries(&request).unwrap();
    let sent = &srv.requests()[0].controls;
    assert_eq!(sent.len(), 2, "the opaque control between them is not sent");
    assert_eq!((sent[0].oid.as_str(), sent[0].critical, sent[0].value.as_slice()), ("1.2.3.4", true, &b"payload"[..]));
    assert_eq!((sent[1].oid.as_str(), sent[1].critical, sent[1].value.len()), ("1.2.3.5", false, 0));
    assert_eq!(res.controls.len(), 1);
    assert_eq!(res.controls[0].get_control_type(), go_ldap::CONTROL_TYPE_PAGING);
    let cs = res.controls[0].as_control_string().unwrap();
    assert!(!cs.criticality);
    assert_eq!(cs.control_value.as_bytes(), seq(&[int(0x02, 0), oct(0x04, b"cookie")]).as_slice());
    let dbg = format!("{:?}", res);
    assert_eq!(dbg, format!("SearchResult {{ Entries: [], Referrals: [], Controls: [{:?}] }}", go_ldap::CONTROL_TYPE_PAGING));
}

#[test]
fn response_controls_are_decoded_leniently() {
    let ctls = tlv(
        0xa0,
        &cat(&[
            seq(&[]),                                                                                                    // empty control: skipped
            seq(&[oct(0x04, b"1.1.1"), crate::it_tests::ber::boolean(true), oct(0x04, b"v")]),                                     // critical with value
            seq(&[oct(0x04, b"2.2.2"), tlv(0x01, &[0x00]), tlv(0x05, &[])]),                                             // not critical, unknown element
            seq(&[oct(0x04, b"3.3.3")]),                                                                                 // OID only
            seq(&[oct(0x04, b"4.4.4"), tlv(0x01, &[])]),                                                                 // boolean without content
        ]),
    );
    let srv = Server::plain(move |item| vec![Out::Frame(message(item.id, result_op(0x65, 0, "", ""), ctls.clone()))]);
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    let got: Vec<(String, bool, String)> = res.controls.iter().map(|other_item| other_item.as_control_string().unwrap()).map(|other_item| (other_item.control_type.clone(), other_item.criticality, other_item.control_value.clone())).collect();
    assert_eq!(
        got,
        vec![("1.1.1".to_string(), true, "v".to_string()), ("2.2.2".to_string(), false, String::new()), ("3.3.3".to_string(), false, String::new()), ("4.4.4".to_string(), false, String::new())]
    );
}

#[test]
fn paging_walks_every_page() {
    let srv = Server::dir(testdir::standard());
    let mut value = dial(&srv);
    let request = search_all(PEOPLE, "(objectClass=inetOrgPerson)", &["uid"]);
    let res = value.search_with_paging(&request, 2).unwrap();
    let uids: Vec<String> = res.entries.iter().map(|entry| attribute(entry, "uid")).collect();
    assert_eq!(uids, vec!["alice", "bob", "carol", "dave", "erin"]);

    let reqs = srv.requests();
    assert_eq!(reqs.len(), 3, "5 entries in pages of 2");
    let mut cookies = Vec::new();
    for req in &reqs {
        let ctl = req.controls.iter().find(|value| value.oid == PAGING_OID).expect("paging control");
        assert!(!ctl.critical);
        let (other_value, _) = crate::it_tests::ber::parse(&ctl.value).unwrap();
        let k = other_value.kids();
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
    let srv = Server::plain(move |item| vec![Out::Frame(message(item.id, result_op(0x65, 0, "", ""), tlv(0xa0, &cat(&[other.clone(), paging.clone()]))))]);
    let res = dial(&srv).search_with_paging(&search_all(BASE, "(a=b)", &[]), 10).unwrap();
    assert!(res.entries.is_empty());
    assert_eq!(srv.requests().len(), 1, "no usable cookie ends the walk");

    // an undecodable paging value is an error
    let bad = seq(&[oct(0x04, PAGING_OID.as_bytes()), oct(0x04, &[0x30])]);
    let srv = Server::plain(move |item| vec![Out::Frame(message(item.id, result_op(0x65, 0, "", ""), tlv(0xa0, &bad)))]);
    let error = dial(&srv).search_with_paging(&search_all(BASE, "(a=b)", &[]), 10).unwrap_err();
    assert_eq!(error.to_string(), "ber: short buffer");
}

#[test]
fn paging_reports_a_failing_page() {
    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 11));
    let error = dial(&srv).search_with_paging(&search_all(PEOPLE, "(uid=*)", &[]), 2).unwrap_err();
    assert!(go_ldap::is_error_with_code(&error, go_ldap::LDAP_RESULT_ADMIN_LIMIT_EXCEEDED), "{}", error);
}

#[test]
fn referrals_are_collected() {
    let reference = |id| msg(id, tlv(0x73, &cat(&[oct(0x04, b"ldap://other/dc=x"), oct(0x04, b"ldap://third/dc=y")])));
    let srv = Server::plain(move |item| {
        vec![
            entry(item.id, ALICE, &[("uid", vec!["alice"])]),
            Out::Frame(reference(item.id)),
            Out::Frame(msg(item.id, tlv(0x65, &cat(&[int(0x0a, 0), oct(0x04, b""), oct(0x04, b""), tlv(0x87, b"credentials"), tlv(0xa3, &oct(0x04, b"ldap://fourth/"))])))),
        ]
    });
    let res = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap();
    assert_eq!(res.entries.len(), 1);
    assert_eq!(res.referrals, vec!["ldap://other/dc=x", "ldap://third/dc=y"], "search references are kept, a referral list on a success is not an error");

    // a referral result code is an error that reports the matched DN and keeps the server's text
    let srv = Server::plain(|item| {
        let referral = tlv(0xa3, &oct(0x04, b"ldap://elsewhere/"));
        vec![Out::Frame(msg(item.id, tlv(0x65, &cat(&[int(0x0a, 10), oct(0x04, b"dc=example"), oct(0x04, b"try elsewhere"), referral]))))]
    });
    let error = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    let le = go_ldap::get_ldap_error(&error).unwrap();
    assert_eq!((le.result_code, le.matched_dn.as_str(), le.unwrap()), (go_ldap::LDAP_RESULT_REFERRAL, "dc=example", Some("try elsewhere")));
}

#[test]
fn an_empty_diagnostic_message_falls_back_to_the_code_name() {
    let srv = Server::plain(|item| vec![done(item.id, 50, "")]);
    let error = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    assert_eq!(error.to_string(), "LDAP Result Code 50 \"Insufficient Access Rights\": Insufficient Access Rights");
    let srv = Server::plain(|item| vec![done(item.id, 999, "")]);
    let error = dial(&srv).search_entries(&search_all(BASE, "(a=b)", &[])).unwrap_err();
    assert_eq!(error.to_string(), "LDAP Result Code 999 \"\": ");
}

// ------------------------------------------------------------------------------------------------
// protocol violations by the server
// ------------------------------------------------------------------------------------------------

pub(super) fn bind_error_for(frame: Vec<u8>) -> anyhow::Error {
    let server = scripted(vec![frame]);
    dial(&server).bind("cn=x", "pw").unwrap_err()
}

pub(super) fn assert_protocol_error(error: &anyhow::Error, code: u16, text: &str) {
    assert_eq!(code_of(error), code, "{}", error);
    assert!(error.to_string().ends_with(text), "{:?} should end with {:?}", error.to_string(), text);
}

#[test]
fn garbage_instead_of_an_ldap_message() {
    let unexpected = go_ldap::ERROR_UNEXPECTED_RESPONSE;
    assert_protocol_error(&bind_error_for(vec![0x04, 0x00]), unexpected, "ldap: unexpected response tag 0x04");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x80]), unexpected, "ldap: unsupported BER length");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x85, 0, 0, 0, 0, 1]), unexpected, "ldap: unsupported BER length");
    assert_protocol_error(&bind_error_for(vec![0x30, 0x84, 0x04, 0x00, 0x00, 0x01]), unexpected, "ldap: response too large");
}
