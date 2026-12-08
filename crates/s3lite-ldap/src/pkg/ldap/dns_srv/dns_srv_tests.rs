use crate::pkg::ldap::dns_srv::lookup_srv::build_query;
use crate::pkg::ldap::dns_srv::lookup_srv::first_addr;
use crate::pkg::ldap::dns_srv::lookup_srv::io_message;
use crate::pkg::ldap::dns_srv::lookup_srv::parse_reply;
use crate::pkg::ldap::dns_srv::lookup_srv::read_header;
use crate::pkg::ldap::dns_srv::lookup_srv::read_srv;
use crate::pkg::ldap::dns_srv::lookup_srv::resolver_conf;
use crate::pkg::ldap::dns_srv::lookup_srv::server_address;
use crate::pkg::ldap::dns_srv::lookup_srv::skip_name;
use crate::pkg::ldap::dns_srv::lookup_srv::wildcard_for;
use std::time::Duration;
use std::net::SocketAddr;
// Unit tests of the resolver internals (child module of dns_srv.rs: they reach its private items).
use super::*;

fn header(id: u16, rcode: u8, qd: u16, an: u16) -> Vec<u8> {
    let mut header = id.to_be_bytes().to_vec();
    header.extend_from_slice(&[0x81, 0x80 | rcode]);
    header.extend_from_slice(&qd.to_be_bytes());
    header.extend_from_slice(&an.to_be_bytes());
    header.extend_from_slice(&[0, 0, 0, 0]);
    header
}

// a resource record: owner name bytes, type, class IN, ttl 60, rdata
fn rr(owner: &[u8], typ: u16, rdata: &[u8]) -> Vec<u8> {
    let mut record = owner.to_vec();
    record.extend_from_slice(&typ.to_be_bytes());
    record.extend_from_slice(&[0, 1, 0, 0, 0, 60]);
    record.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    record.extend_from_slice(rdata);
    record
}

fn srv_data(prio: u16, weight: u16, port: u16, target: &[u8]) -> Vec<u8> {
    let mut data = [prio, weight, port].iter().flat_map(|value| value.to_be_bytes()).collect::<Vec<u8>>();
    data.extend_from_slice(target);
    data
}

// "ldap.org."
const NAME: &[u8] = &[4, b'l', b'd', b'a', b'p', 3, b'o', b'r', b'g', 0];

#[test]
fn the_system_configuration_is_read() {
    let system = resolver_conf();
    assert!(!system.servers.is_empty() && system.attempts >= 1 && system.timeout >= Duration::from_secs(1));
}

#[test]
fn domain_names_follow_net_is_domain_name() {
    let long_ok = "a.".repeat(126) + "a"; // 253 bytes
    let rooted = "a.".repeat(127); // 254 bytes with the root dot
    let unrooted_254 = "a.".repeat(126) + "aa";
    let valid = [".", "a", "a.b.", "A-b.c", "_srv._tcp.example.com.", "1a", "x1.y2.", "a-b-c.d"];
    for n in valid.iter().map(std::string::ToString::to_string).chain([long_ok, rooted, "x".repeat(63) + ".a", "a".repeat(63)]) {
        assert!(is_domain_name(&n), "{:?} is a domain name", n);
    }
    let invalid = ["", "-a", "a-", "a..b", ".a", "a b", "1.2.3", "10.0.0.1.", "a.-b", "a-.b", "a.b-", "\u{e9}.example", "a!", "a_b!", "a/b"];
    for n in invalid.iter().map(std::string::ToString::to_string).chain([unrooted_254, "a".repeat(255), "x".repeat(64) + ".a", "x".repeat(64)]) {
        assert!(!is_domain_name(&n), "{:?} is not a domain name", n);
    }
}

#[test]
fn domain_bytes_depend_on_their_neighbours() {
    for (byte, last, partlen, ok) in [
        (b'a', b'.', 0, true),
        (b'Z', b'x', 5, true),
        (b'_', b'.', 0, true),
        (b'9', b'-', 3, true),
        (b'-', b'a', 1, true),
        (b'-', b'.', 0, false),
        (b'.', b'a', 1, true),
        (b'.', b'.', 0, false),
        (b'.', b'-', 2, false),
        (b'.', b'a', 64, false),
        (b' ', b'a', 1, false),
        (b'/', b'a', 1, false),
    ] {
        assert_eq!(domain_byte_ok(byte, last, partlen), ok, "{:?} after {:?}, label length {}", byte as char, last as char, partlen);
    }
}

#[test]
fn names_are_read_with_compression_pointers() {
    assert_eq!(read_name(&[0], 0).unwrap(), (".".to_string(), 1), "the root");
    assert_eq!(read_name(NAME, 0).unwrap(), ("ldap.org.".to_string(), 10));
    let message = [vec![3, b'f', b'o', b'o', 0], vec![3, b'b', b'a', b'r', 0xc0, 0]].concat();
    assert_eq!(read_name(&message, 5).unwrap(), ("bar.foo.".to_string(), 11), "the name ends behind the first pointer");
    assert_eq!(read_name(&[0xc0, 0x00], 0).unwrap_err(), "too many compression pointers");
    assert_eq!(read_name(&[0xc0], 0).unwrap_err(), "short read");
    assert_eq!(read_name(&[5, b'a'], 0).unwrap_err(), "short read");
    assert_eq!(read_name(&[], 0).unwrap_err(), "short read");
    assert_eq!(read_name(&[3, b'a', b'b', b'c'], 0).unwrap_err(), "short read", "no terminating zero");
}

#[test]
fn names_are_skipped_by_their_encoded_length() {
    assert_eq!(skip_name(&[0], 0).unwrap(), 1);
    assert_eq!(skip_name(NAME, 0).unwrap(), 10);
    assert_eq!(skip_name(&[1, b'a', 0xc0, 0x00, 9], 0).unwrap(), 4, "a pointer ends the name");
    assert_eq!(skip_name(&[3, b'a'], 0).unwrap_err(), "short read");
    assert_eq!(skip_name(&[], 0).unwrap_err(), "short read");
}

#[test]
fn headers_and_srv_data_must_be_complete() {
    let message = rr(&[0], 33, &srv_data(1, 2, 3, &[0]));
    let (name, typ, reader, rdlen) = read_header(&message, 0).unwrap();
    assert_eq!((name.as_str(), typ, reader, rdlen), (".", 33, 11, 7));
    assert_eq!(read_srv(&message, reader).unwrap(), SRV { priority: 1, weight: 2, port: 3, target: ".".into() });
    assert_eq!(read_header(&message[..8], 0).unwrap_err(), "short read");
    assert_eq!(read_header(&[], 0).unwrap_err(), "short read");
    assert_eq!(read_srv(&message, message.len() - 3).unwrap_err(), "short read");
    assert_eq!(read_srv(&message[..reader + 6], reader).unwrap_err(), "short read", "no target name");
}

fn question() -> Vec<u8> {
    [NAME.to_vec(), vec![0, 33, 0, 1]].concat()
}

fn good_srv() -> Vec<u8> {
    rr(&[0xc0, 12], 33, &srv_data(5, 6, 389, NAME))
}

fn cname_record() -> Vec<u8> {
    rr(&[0xc0, 12], 5, &[0])
}

#[test]
fn replies_with_answers_are_parsed() {
    let message = [header(7, 0, 1, 1), question(), good_srv()].concat();
    match parse_reply(7, &message).unwrap() {
        Reply::Answers(cname, recs) => {
            assert_eq!(cname, "ldap.org.", "the owner of the first SRV record");
            assert_eq!(recs, vec![SRV { target: "ldap.org.".into(), port: 389, priority: 5, weight: 6 }]);
        }
        _ => panic!("expected answers"),
    }
    // other record types are skipped, and the question may use a pointer
    let message = [header(7, 0, 1, 2), question(), cname_record(), good_srv()].concat();
    assert!(matches!(parse_reply(7, &message).unwrap(), Reply::Answers(_, records) if records.len() == 1));
    let ptr_question = vec![0xc0, 0x00, 0, 33, 0, 1];
    let message = [header(7, 0, 1, 1), ptr_question, good_srv()].concat();
    assert!(matches!(parse_reply(7, &message).unwrap(), Reply::Answers(..)));
}

#[test]
fn replies_without_srv_records_or_with_error_codes_are_classified() {
    let only_cname = [header(7, 0, 1, 1), question(), cname_record()].concat();
    assert!(matches!(parse_reply(7, &only_cname).unwrap(), Reply::NoSuchHost), "no SRV record at all");
    assert!(matches!(parse_reply(7, &header(7, 3, 0, 0)).unwrap(), Reply::NoSuchHost));
    assert!(matches!(parse_reply(7, &header(7, 5, 0, 0)).unwrap(), Reply::Misbehaving));
    assert!(matches!(parse_reply(7, &header(7, 2, 0, 0)).unwrap(), Reply::Misbehaving));
}

#[test]
fn malformed_replies_are_rejected() {
    let error = |id: u16, message: &[u8]| parse_reply(id, message).err();
    assert_eq!(error(8, &header(7, 0, 0, 0)).as_deref(), Some("server misbehaving"), "another query's id");
    assert_eq!(error(7, &[0; 11]).as_deref(), Some("server misbehaving"));
    let cut_question = [header(7, 0, 1, 1), vec![3, b'a']].concat();
    assert_eq!(error(7, &cut_question).as_deref(), Some("short read"), "cut-off question");
    let rooted_srv = rr(&[0], 33, &srv_data(5, 6, 389, NAME));
    let fewer = [header(7, 0, 0, 3), rooted_srv].concat();
    assert_eq!(error(7, &fewer).as_deref(), Some("short read"), "fewer answers than announced");
    let looping = [header(7, 0, 0, 1), good_srv()].concat();
    assert_eq!(error(7, &looping).as_deref(), Some("too many compression pointers"), "an owner pointing at itself");
}

#[test]
fn queries_are_built_from_rooted_names() {
    let query = build_query(0x1234, "ldap.org.").unwrap();
    assert_eq!(&query[..2], &[0x12, 0x34]);
    assert_eq!(&query[2..12], &[1, 0, 0, 1, 0, 0, 0, 0, 0, 0], "recursion desired, one question");
    assert_eq!(&query[12..], &[NAME, &[0, 33, 0, 1]].concat()[..]);
    assert_eq!(build_query(1, "ldap.org").unwrap(), build_query(1, "ldap.org.").unwrap());
    assert_eq!(build_query(1, "a..org").unwrap_err(), "invalid domain name");
    assert_eq!(build_query(1, &format!("{}.org", "x".repeat(64))).unwrap_err(), "invalid domain name");
    assert!(build_query(1, &format!("{}.org", "x".repeat(63))).is_ok());
}

#[test]
fn io_errors_get_reference_style_messages() {
    use std::io::{Error, ErrorKind};
    assert_eq!(io_message(&Error::from(ErrorKind::TimedOut), "s"), "i/o timeout");
    assert_eq!(io_message(&Error::from(ErrorKind::WouldBlock), "s"), "i/o timeout");
    assert_eq!(io_message(&Error::from(ErrorKind::ConnectionRefused), "s"), "connection refused");
    assert_eq!(io_message(&Error::other("boom"), "s"), "boom");
}

#[test]
fn server_names_must_resolve_to_an_address() {
    let mut none = std::iter::empty::<SocketAddr>();
    assert_eq!(first_addr(&mut none).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
    let one = "127.0.0.1:53".parse::<SocketAddr>().unwrap();
    assert_eq!(first_addr(&mut vec![one].into_iter()).unwrap(), one);
    assert!(server_address("no-port").is_err());
    assert_eq!(server_address("127.0.0.1:53").unwrap(), one);
    assert_eq!(wildcard_for(&one).to_string(), "0.0.0.0:0");
    assert_eq!(wildcard_for(&"[::1]:53".parse().unwrap()).to_string(), "[::]:0");
}

#[test]
fn records_are_ordered_by_priority_and_shuffled_by_weight() {
    let mut recs: Vec<SRV> = (0..40u16).map(|i| SRV { target: format!("h{}.", i), port: i, priority: (i * 7) % 5, weight: (i * 13) % 11 }).collect();
    let mut before: Vec<u16> = recs.iter().map(|record| record.port).collect();
    sort_by_priority_weight(&mut recs);
    assert!(recs.windows(2).all(|w| w[0].priority <= w[1].priority), "priorities never go down");
    let mut after: Vec<u16> = recs.iter().map(|record| record.port).collect();
    before.sort();
    after.sort();
    assert_eq!(before, after, "nothing lost, nothing duplicated");

    // a single heavy record wins nearly always; with weight 0 everywhere the order is still a permutation
    let mut first_is_heavy = 0;
    for _ in 0..200 {
        let mut records = vec![SRV { target: "a.".into(), port: 1, priority: 1, weight: 1000 }, SRV { target: "b.".into(), port: 2, priority: 1, weight: 1 }];
        shuffle_by_weight(&mut records);
        first_is_heavy += (records[0].port == 1) as usize;
    }
    assert!(first_is_heavy > 150, "{} of 200", first_is_heavy);
    let mut z = vec![SRV { target: "a.".into(), port: 1, priority: 1, weight: 0 }; 3];
    shuffle_by_weight(&mut z);
    assert_eq!(z.len(), 3);
}
