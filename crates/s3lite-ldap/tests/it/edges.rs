//! Boundary and refusal behaviour of the LDAP client: URL and server address forms, DN list escaping, group filter
//! placeholders, wire encodings and hostile replies of a directory or DNS server.
use crate::ber::{int, seq};
use crate::dnsstub::{answer, encode_name, srv_rr, stub, udp_server};
use crate::fake::{Filter, Op, Out, Server, message};
use crate::testdir::{ALICE, BASE, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use crate::{testdir, tls};
use s3lite_ldap::pkg::ldap::Config;
use s3lite_ldap::pkg::ldap::dns_srv::{DnsConf, lookup_srv_with};
use s3lite_ldap::pkg::ldapv3;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

const T5: Duration = Duration::from_secs(5);

fn config(server_addr: &str) -> Config {
    Config {
        enabled: true,
        server_addr: server_addr.into(),
        server_insecure: true,
        lookup_bind_dn: SVC_DN.into(),
        lookup_bind_password: SVC_PW.into(),
        user_dn_search_base_dist_name: PEOPLE.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        group_search_base_dist_name: GROUPS.into(),
        group_search_filter: "(&(objectClass=groupOfNames)(member=%d))".into(),
        ..Default::default()
    }
}

fn dial(url: &str, options: Vec<ldapv3::DialOpt>) -> anyhow::Error {
    match ldapv3::dial_url(url, options) {
        Ok(_) => panic!("{url} must not connect"),
        Err(error) => error,
    }
}

#[test]
fn a_percent_sign_that_names_no_placeholder_reaches_the_server_literally() {
    let server = Server::dir(testdir::standard());
    let mut config = config(&server.addr());
    config.group_search_filter = "(&(description=100%x)(member=%d))".into();
    let validation = config.ensure_valid();
    assert!(validation.is_ok(), "{}", validation.format_error());
    let mut connection = config.open_connection().unwrap();
    config.lookup_bind(&mut connection).unwrap();
    let groups = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap();
    assert!(groups.is_empty(), "no group has that description: {groups:?}");
    let Some(Op::Search { filter, .. }) = server.searches().pop() else {
        panic!("a group search was sent");
    };
    assert_eq!(
        filter,
        Filter::And(vec![
            Filter::Eq("description".into(), "100%x".into()),
            Filter::Eq("member".into(), ALICE.into()),
        ])
    );
}

#[test]
fn a_bracketed_server_address_without_a_port_is_dialled_as_ipv6() {
    let Err(error) = config("[::1]").open_connection() else {
        panic!("nothing listens on the LDAP port of ::1");
    };
    let code = ldapv3::get_ldap_error(&error).map(|ldap_error| ldap_error.result_code);
    assert_eq!(code, Some(ldapv3::LDAP_RESULT_CONNECT_ERROR), "a dial failure, not a parse failure: {error}");
}

#[test]
fn an_escaped_delimiter_does_not_split_a_base_dn_list() {
    let mut config = config("127.0.0.1:1");
    config.user_dn_search_base_dist_name = r"ou=a\;b,dc=example,dc=org;ou=c,dc=example,dc=org".into();
    let validation = config.validate_offline();
    assert!(validation.is_ok(), "{}", validation.format_error());
    let bases: Vec<String> = config.get_user_dn_search_base_dist_names().into_iter().map(|base| base.original).collect();
    assert_eq!(bases, vec![r"ou=a\;b,dc=example,dc=org".to_string(), "ou=c,dc=example,dc=org".to_string()]);
}

#[test]
fn a_base_dn_listed_twice_in_another_spelling_is_refused() {
    let mut config = config("127.0.0.1:1");
    config.user_dn_search_base_dist_name = "ou=people,dc=example,dc=org;OU=people, DC=example, DC=org".into();
    let validation = config.validate_offline();
    assert!(!validation.is_ok());
    assert!(validation.detail.contains("duplicates"), "{}", validation.detail);
}

#[test]
fn a_bracketed_url_host_needs_no_port_and_takes_nothing_else_after_the_bracket() {
    let error = dial("ldap://[::1]", vec![ldapv3::DialOpt::Timeout(T5)]);
    let code = ldapv3::get_ldap_error(&error).map(|ldap_error| ldap_error.result_code);
    assert_eq!(code, Some(ldapv3::LDAP_RESULT_CONNECT_ERROR), "{error}");
    assert!(!error.to_string().contains("invalid URL"), "{error}");
    for url in ["ldap://[::1]389", "ldap://[::1"] {
        let error = dial(url, Vec::new());
        assert!(error.to_string().contains("invalid URL"), "{url}: {error}");
    }
}

#[test]
fn a_host_that_is_no_tls_server_name_is_refused_before_the_handshake() {
    let server = Server::dir_ldaps(testdir::standard());
    let error = dial(
        &format!("ldaps://127.1:{}", server.port),
        vec![ldapv3::DialOpt::Timeout(T5), ldapv3::DialOpt::TLSConfig(tls::client_config())],
    );
    assert!(error.to_string().contains("invalid TLS server name"), "{error}");
    assert!(server.binds().is_empty());
}

#[test]
fn a_reply_with_an_unsupported_length_encoding_is_refused() {
    let indefinite = vec![0x61, 0x80];
    let five_length_bytes = vec![0x61, 0x85, 0, 0, 0, 0, 0];
    // the response itself is whole, a length inside it says four bytes follow and only none do
    let truncated_inner_length = vec![0x61, 0x02, 0x02, 0x84];
    for operation in [indefinite, five_length_bytes, truncated_inner_length] {
        let mut frame = Some(seq(&[int(0x02, 1), operation]));
        let server = Server::plain(move |_| frame.take().map(Out::Frame).into_iter().collect());
        let mut connection = ldapv3::dial_url(&server.url(), vec![ldapv3::DialOpt::Timeout(T5)]).unwrap();
        connection.set_timeout(T5);
        let error = connection.unauthenticated_bind("cn=x").unwrap_err();
        assert!(error.to_string().contains("ber: unsupported length encoding"), "{error}");
    }
}

#[test]
fn negative_and_high_bit_integers_are_encoded_minimally() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x30);
        assert!(header[1] < 0x80, "a short request");
        let mut request = vec![0u8; usize::from(header[1])];
        stream.read_exact(&mut request).unwrap();
        let done = message(1, vec![0x65, 0x07, 0x0a, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00], Vec::new());
        stream.write_all(&done).unwrap();
        request
    });
    let mut connection = ldapv3::dial_url(&format!("ldap://{address}"), vec![ldapv3::DialOpt::Timeout(T5)]).unwrap();
    connection.set_timeout(T5);
    let request = ldapv3::SearchRequest {
        base_dn: BASE.into(),
        scope: ldapv3::SCOPE_WHOLE_SUBTREE,
        filter: "(uid=a)".into(),
        size_limit: -256,
        time_limit: 128,
        ..Default::default()
    };
    assert!(connection.search_entries(&request).unwrap().entries.is_empty());
    let sent = server.join().unwrap();
    let limits = [0x02, 0x02, 0xff, 0x00, 0x02, 0x02, 0x00, 0x80];
    assert!(sent.windows(limits.len()).any(|window| window == limits), "{sent:02x?}");
}

fn resolver(server: String, timeout: Duration) -> DnsConf {
    DnsConf { servers: vec![server], search: Vec::new(), ndots: 1, timeout, attempts: 1 }
}

fn lookup_error(server: &str, timeout: Duration) -> String {
    let conf = resolver(server.into(), timeout);
    lookup_srv_with(&conf, "ldap", "tcp", "example.com").unwrap_err().to_string()
}

#[test]
fn a_socket_the_resolver_cannot_use_is_reported_with_the_server() {
    // a zero timeout cannot be set on a socket, a broadcast address cannot be connected, port 0 cannot be sent to
    for (server, timeout) in [("127.0.0.1:53", Duration::ZERO), ("255.255.255.255:53", T5), ("127.0.0.1:0", T5)] {
        let error = lookup_error(server, timeout);
        let prefix = format!("lookup _ldap._tcp.example.com on {server}: ");
        assert!(error.starts_with(&prefix), "{error}");
    }
}

fn target_of(labels: &[usize]) -> String {
    labels.iter().map(|length| "a".repeat(*length) + ".").collect()
}

#[test]
fn a_target_name_beyond_the_dns_limits_is_refused() {
    for target in [target_of(&[70]), target_of(&[60, 60, 60, 60, 60])] {
        let server = stub(vec![(1, 1, 389, target.clone())], 0);
        let error = lookup_error(&server, T5);
        assert!(error.contains("records which contain invalid names"), "{target}: {error}");
    }
    // the longest name the protocol allows: 254 characters with the root dot
    let longest = target_of(&[62, 62, 62, 62, 1]);
    assert_eq!(longest.len(), 254);
    let server = stub(vec![(1, 1, 389, longest.clone())], 0);
    let (_, records) = lookup_srv_with(&resolver(server, T5), "ldap", "tcp", "example.com").unwrap();
    assert_eq!(records[0].target, longest);
}

#[test]
fn a_target_whose_label_holds_a_dot_is_refused() {
    let server = udp_server(|query| {
        let mut response = answer(query, &[], 0);
        response[7] = 1;
        let mut record = srv_rr(1, 1, 389, "ax.");
        let last_of_label = record.len() - 2;
        record[last_of_label] = b'.'; // one label of the two bytes "a."
        response.extend_from_slice(&record);
        Some(response)
    });
    let error = lookup_error(&server, T5);
    assert!(error.contains("records which contain invalid names"), "{error}");
}

#[test]
fn a_question_section_that_uses_name_compression_is_skipped() {
    let server = udp_server(|query| {
        let mut response = answer(query, &[], 0);
        response[5] = 2; // a second question, named by a pointer to the first one
        response.extend_from_slice(&[0xc0, 0x0c, 0, 33, 0, 1]);
        response[7] = 1;
        response.extend_from_slice(&srv_rr(1, 1, 636, "ldap.example.com."));
        Some(response)
    });
    let (cname, records) = lookup_srv_with(&resolver(server, T5), "ldap", "tcp", "example.com").unwrap();
    assert_eq!(cname, "_ldap._tcp.example.com.");
    assert_eq!((records[0].target.as_str(), records[0].port), ("ldap.example.com.", 636));
    assert_eq!(encode_name("a.b."), vec![1, b'a', 1, b'b', 0]);
}
