//! Panic paths (spec ef978715, directive 5): user callbacks that panic, a server that dies mid-session, and
//! hostile bytes from either side of the wire. A panic must never corrupt shared state, and parsing must never
//! panic on input it did not expect.
use crate::ber::{cat, int, oct, seq, tlv};
use s3lite_testkit::ldap_server::fake::{Op, Out, Server, done, entry, message, paging_control, result_op};
use crate::testdir::{self, ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::go_ldap;
use s3lite_ldap::pkg::ldap::{self, Config};
use s3lite_testkit::catch_panic;
use std::time::{Duration, Instant};

const T5: Duration = Duration::from_secs(5);

fn dial(srv: &Server) -> go_ldap::Conn {
    let mut test_dial_url = go_ldap::dial_url(&srv.url(), vec![go_ldap::DialOpt::Timeout(T5)]).expect("dial");
    test_dial_url.set_timeout(T5);
    test_dial_url
}

fn request(base: &str, filter: &str, controls: Option<Vec<Box<dyn go_ldap::Control>>>) -> go_ldap::SearchRequest {
    go_ldap::SearchRequest {
        base_dn: base.into(),
        scope: go_ldap::SCOPE_WHOLE_SUBTREE,
        filter: filter.into(),
        controls: controls.unwrap_or_default(),
        ..Default::default()
    }
}

struct Exploding;
impl go_ldap::Control for Exploding {
    fn get_control_type(&self) -> String {
        "1.2.3".into()
    }
    fn as_control_string(&self) -> Option<&go_ldap::ControlString> {
        panic!("control exploded")
    }
}

#[test]
fn a_panicking_control_leaves_the_connection_usable() {
    let srv = Server::dir(testdir::standard());
    let mut conn = dial(&srv);
    let boom: Vec<Box<dyn go_ldap::Control>> = vec![Box::new(Exploding)];
    let caught = catch_panic(|| conn.search_entries(&request(BASE, "(uid=alice)", Some(boom))).map(|caught| caught.entries.len()));
    assert_eq!(caught.err(), Some("control exploded".to_string()));
    assert!(srv.requests().is_empty(), "the request was never sent");

    let res = conn.search_entries(&request(PEOPLE, "(uid=alice)", None)).expect("the connection is intact");
    assert_eq!(res.entries.len(), 1);
    assert_eq!(srv.requests()[0].id, 1, "no message id was used up by the failed call");
    conn.bind(SVC_DN, SVC_PW).unwrap();
}

#[test]
fn a_panic_on_one_thread_does_not_disturb_another_connection() {
    let srv = Server::dir(testdir::standard());
    let url = srv.url();
    let victim = std::thread::spawn({
        let url = url;
        move || {
            let mut conn = go_ldap::dial_url(&url, vec![]).unwrap();
            let boom: Vec<Box<dyn go_ldap::Control>> = vec![Box::new(Exploding)];
            let _ = conn.search_entries(&request(BASE, "(uid=alice)", Some(boom)));
        }
    });
    let joined = victim.join();
    assert!(joined.is_err(), "the panic surfaces as a join error");
    let message = joined.unwrap_err().downcast_ref::<&str>().map(std::string::ToString::to_string);
    assert_eq!(message.as_deref(), Some("control exploded"));
    let mut conn = dial(&srv);
    conn.bind(SVC_DN, SVC_PW).expect("other connections are unaffected");
}

// A search answer with an entry, a reference and a done message that carries controls.
fn valid_answer(id: i64) -> Vec<u8> {
    let attributes = seq(&[seq(&[oct(0x04, b"cn"), tlv(0x31, &oct(0x04, b"Alice"))])]);
    let entry = seq(&[int(0x02, id), tlv(0x64, &cat(&[oct(0x04, ALICE.as_bytes()), attributes]))]);
    let reference = seq(&[int(0x02, id), tlv(0x73, &oct(0x04, b"ldap://elsewhere/"))]);
    let done = message(id, result_op(0x65, 0, "", ""), paging_control(b"next"));
    cat(&[entry, reference, done])
}

#[test]
fn truncated_answers_are_errors_not_panics() {
    let full = valid_answer(1);
    let mut errors = 0;
    for cut in 0..full.len() {
        let part = full[..cut].to_vec();
        let srv = Server::plain(move |_| vec![Out::Frame(part.clone()), Out::Close]);
        let mut conn = dial(&srv);
        let caught = catch_panic(|| conn.search_entries(&request(BASE, "(a=b)", None)).is_err());
        assert_eq!(caught, Ok(true), "an answer cut at byte {} of {} is a failed search", cut, full.len());
        errors += 1;
    }
    assert_eq!(errors, full.len());
    // the whole thing works
    let srv = Server::plain(move |_| vec![Out::Frame(full.clone())]);
    let res = dial(&srv).search_entries(&request(BASE, "(a=b)", None)).unwrap();
    assert_eq!((res.entries.len(), res.referrals.len(), res.controls.len()), (1, 1, 1));
}

#[test]
fn corrupted_answers_never_panic() {
    let full = valid_answer(1);
    for at in 0..full.len() {
        for flip in [0x00u8, 0xff] {
            let mut bad = full.clone();
            bad[at] = flip;
            let srv = Server::plain(move |_| vec![Out::Frame(bad.clone()), Out::Close]);
            let mut conn = dial(&srv);
            conn.set_timeout(Duration::from_millis(500));
            let caught = catch_panic(|| conn.search_entries(&request(BASE, "(a=b)", None)).is_ok());
            assert!(caught.is_ok(), "byte {} set to {:#x} made the client panic: {:?}", at, flip, caught);
        }
    }
}

#[test]
fn a_server_that_dies_mid_session_is_reported_not_hung() {
    let directory = testdir::standard();
    let srv = Server::plain(move |request| match &request.op {
        Op::Search { .. } => panic!("the directory crashed"),
        _ => directory.handle(request),
    });
    let mut config = Config {
        enabled: true,
        server_addr: srv.addr(),
        server_insecure: true,
        lookup_bind_dn: SVC_DN.into(),
        lookup_bind_password: SVC_PW.into(),
        user_dn_search_base_dist_name: PEOPLE.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    };
    let test_now = Instant::now();
    let ensure_valid = config.ensure_valid();
    assert!(test_now.elapsed() < Duration::from_secs(5), "{:?}", test_now.elapsed());
    assert_eq!(ensure_valid.result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(ensure_valid.detail.contains("could not read response"), "{}", ensure_valid.detail);
}

fn seeds() -> Vec<String> {
    [
        "cn=Jo\\, Doe+sn=x,ou=People,dc=example,dc=org",
        "CN = \\41\\62 , dc=\u{e9}\u{20ac}\u{1f600}",
        "cn=#04024869,dc=#0481",
        "cn=\\#x\\ ,a\\=b=\\zz,;;++==",
        "(&(a=b)(|(c=*d*e)(!(f>=1)))(g:dn:1.2.3:=\\28x\\29)(h~=\u{e9}))",
        "(a=\\)",
        "(\u{1f600}=\u{e9}*\u{20ac})",
        "((((((((((a=b))))))))))",
        "(cn:=*)(x=y",
        "\\",
        "\0\0=\0",
        "(&",
        "#",
        "a=b\\",
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect()
}

fn prefixes(text: &str) -> Vec<String> {
    text.char_indices().map(|(i, _)| text[..i].to_string()).chain(std::iter::once(text.to_string())).collect()
}

#[test]
fn text_parsers_never_panic() {
    let mut inputs = Vec::new();
    for seed in seeds() {
        inputs.extend(prefixes(&seed));
        let suffixes: Vec<String> = seed.char_indices().map(|(i, _)| seed[i..].to_string()).collect();
        inputs.extend(suffixes);
    }
    assert!(inputs.len() > 300);
    for input in &inputs {
        let caught = catch_panic(|| {
            let _ = go_ldap::parse_dn(input);
            let _ = ldap::normalize_dn(input);
            let _ = ldap::decode_dn(input);
            let _ = go_ldap::compile_filter(input);
            (go_ldap::escape_dn(input), go_ldap::escape_filter(input))
        });
        let (dn, filter) = caught.unwrap_or_else(|panic_message| panic!("input {:?} made a parser panic: {}", input, panic_message));
        assert!(dn.len() >= input.len() && filter.len() >= input.len(), "escaping never shortens");
    }
}

#[test]
fn escaped_values_round_trip_through_the_parsers() {
    // for every seed: EscapeDN output is accepted as a DN value and gives the original text back
    for seed in seeds() {
        let dn = format!("cn={}", go_ldap::escape_dn(&seed));
        let parsed = catch_panic(|| go_ldap::parse_dn(&dn)).unwrap_or_else(|error| panic!("{:?}: {}", dn, error));
        match parsed {
            Ok(parsed_dn) => assert_eq!(parsed_dn.rd_ns[0].attributes[0].value, seed, "{:?}", seed),
            // NUL is escaped as \00, which the strict decoder rejects only when it cannot be a value: all must parse
            Err(parse_error) => panic!("EscapeDN({:?}) = {:?} does not parse: {}", seed, dn, parse_error),
        }
    }
}
