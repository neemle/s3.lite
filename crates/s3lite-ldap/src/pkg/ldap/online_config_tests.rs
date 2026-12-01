use super::super::{
    BaseDNInfo, CONNECTIVITY_ERROR, Config, Conn, GROUP_MEMBERSHIPS_LOOKUP_ERROR, LOOKUP_BIND_ERROR,
    USER_DN_LOOKUP_ERROR, USER_SEARCH_PARAMS_MISCONFIGURED, lookup_dn, parse_dn,
};
use super::super::config::connector_tests::Directory;
use super::super::constants::LOOKUP_CONNECT_SUGGESTION;
use anyhow::anyhow;
use s3lite_testkit::ldap_server::ber;
use std::io::{self, Cursor, Read, Write};
use std::sync::{Arc, Mutex};

const PEOPLE: &str = "ou=People,dc=example,dc=net";
const GROUPS: &str = "ou=Teams,dc=example,dc=net";
const ACCOUNT: &str = "uid=alice,ou=People,dc=example,dc=net";
const AUDITORS: &str = "cn=Auditors,ou=Teams,dc=example,dc=net";

struct Script {
    replies: Cursor<Vec<u8>>,
    requests: Arc<Mutex<Vec<u8>>>,
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.replies.read(buffer)
    }
}

impl Write for Script {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.requests.lock().unwrap().write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn scripted_connection(frames: impl IntoIterator<Item = Vec<u8>>) -> (Conn, Arc<Mutex<Vec<u8>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let connection = Conn::with_test_stream(Script {
        replies: Cursor::new(frames.into_iter().flatten().collect()),
        requests: requests.clone(),
    });
    (connection, requests)
}

fn element(tag: u8, content: &[u8]) -> Vec<u8> {
    let length = u8::try_from(content.len()).unwrap();
    assert!(length < 128, "these fixtures use short BER memory frames");
    let mut encoded = vec![tag, length];
    encoded.extend_from_slice(content);
    encoded
}

fn reply(id: u8, operation: u8, content: &[u8]) -> Vec<u8> {
    element(0x30, &[element(0x02, &[id]), element(operation, content)].concat())
}

fn result(id: u8, operation: u8, code: u8, message: &str) -> Vec<u8> {
    let content = [
        element(0x0a, &[code]),
        element(0x04, b""),
        element(0x04, message.as_bytes()),
    ]
    .concat();
    reply(id, operation, &content)
}

fn bind_reply(id: u8, code: u8, message: &str) -> Vec<u8> {
    result(id, 0x61, code, message)
}

fn search_result(id: u8, code: u8, message: &str) -> Vec<u8> {
    result(id, 0x65, code, message)
}

fn entry(id: u8, dn: &str, attributes: &[(&str, &str)]) -> Vec<u8> {
    let attributes: Vec<u8> = attributes
        .iter()
        .flat_map(|&(name, value)| {
            element(
                0x30,
                &[
                    element(0x04, name.as_bytes()),
                    element(0x31, &element(0x04, value.as_bytes())),
                ]
                .concat(),
            )
        })
        .collect();
    let entry = [element(0x04, dn.as_bytes()), element(0x30, &attributes)].concat();
    reply(id, 0x64, &entry)
}

fn configured_directory() -> Config {
    Config {
        enabled: true,
        server_addr: "directory.example:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=net".into(),
        lookup_bind_password: "test-lookup-password".into(),
        user_dn_search_base_dist_name: PEOPLE.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        user_dn_attributes: "mail".into(),
        group_search_base_dist_name: GROUPS.into(),
        group_search_filter: "(&(memberUid=%s)(member=%d))".into(),
        ..Default::default()
    }
}

fn contains_request_value(transcript: &[u8], value: &str) -> bool {
    let encoded = element(0x04, value.as_bytes());
    transcript.windows(encoded.len()).any(|part| part == encoded)
}

fn base_dn(dn: &str) -> BaseDNInfo {
    BaseDNInfo {
        original: dn.into(),
        server_dn: dn.into(),
        parsed: parse_dn(dn).unwrap(),
    }
}

fn validation_connection() -> (Conn, Arc<Mutex<Vec<u8>>>) {
    scripted_connection([
        bind_reply(1, 0, ""),
        entry(2, PEOPLE, &[]),
        search_result(2, 0, ""),
        entry(3, GROUPS, &[]),
        search_result(3, 0, ""),
    ])
}

#[test]
fn online_validation_and_lookup_use_the_directory_dns_and_attributes() {
    let mut config = configured_directory();
    let (setup, setup_requests) = validation_connection();
    let (lookup, requests) = scripted_connection([
        bind_reply(1, 0, ""),
        entry(2, ACCOUNT, &[("mail", "alice@example.net")]),
        search_result(2, 0, ""),
        entry(3, AUDITORS, &[]),
        search_result(3, 0, ""),
    ]);
    let directory = Directory::with_connections([Ok(setup), Ok(lookup)]);

    let (user, validation) = config.validate_lookup_with("alice", &directory);

    assert!(validation.is_ok(), "{}", validation.format_error());
    assert_eq!(config.get_user_dn_search_base_dist_names()[0].server_dn, PEOPLE);
    assert_eq!(config.get_group_search_base_dist_names()[0].server_dn, GROUPS);
    let user = user.unwrap();
    assert_eq!(user.dn, ACCOUNT);
    assert_eq!(user.dn_attributes["mail"], ["alice@example.net"]);
    assert_eq!(user.group_dn_memberships, [AUDITORS]);

    let setup_requests = setup_requests.lock().unwrap();
    for value in [PEOPLE, GROUPS, "1.1"] {
        assert!(contains_request_value(&setup_requests, value));
    }
    let unbind = reply(4, 0x42, &[]);
    assert!(setup_requests.ends_with(&unbind));
    let requests = requests.lock().unwrap();
    for value in [PEOPLE, "mail", "alice", GROUPS, ACCOUNT] {
        assert!(
            contains_request_value(&requests, value),
            "missing LDAP request value {value}"
        );
    }
    assert!(requests.ends_with(&unbind));
}

#[test]
fn diagnostic_lookup_reports_a_disconnect_after_successful_validation() {
    let mut config = configured_directory();
    let (setup, requests) = validation_connection();
    let directory = Directory::with_connections([Ok(setup), Err(anyhow!("connection refused"))]);

    let (user, validation) = config.validate_lookup_with("alice", &directory);

    assert!(user.is_none());
    assert_eq!(validation.result, CONNECTIVITY_ERROR);
    assert_eq!(validation.err_cause.as_deref(), Some("connection refused"));
    assert_eq!(validation.suggestion, LOOKUP_CONNECT_SUGGESTION);
    assert!(requests.lock().unwrap().ends_with(&reply(4, 0x42, &[])));
}

#[test]
fn base_dn_lookup_separates_a_missing_object_from_a_failed_search() {
    let (mut missing, requests) = scripted_connection([search_result(1, 32, "entry missing")]);
    assert!(lookup_dn(&mut missing, PEOPLE, &[]).unwrap().is_none());
    assert!(contains_request_value(&requests.lock().unwrap(), "1.1"));

    let (mut denied, requests) = scripted_connection([search_result(1, 50, "insufficient access")]);
    let result = lookup_dn(&mut denied, PEOPLE, &["mail".into()]).unwrap_err();
    assert!(result.to_string().contains("insufficient access"));
    assert!(contains_request_value(&requests.lock().unwrap(), "mail"));

    let mut config = configured_directory();
    let (mut no_base, _) = scripted_connection([bind_reply(1, 0, ""), search_result(2, 32, "entry missing")]);
    let validation = config.validate_with_conn(false, Some(&mut no_base));
    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("not found in the LDAP server"));
}

#[test]
fn lookup_bind_without_a_password_reports_anonymous_access_rejection() {
    let mut config = configured_directory();
    config.lookup_bind_password.clear();
    let (connection, requests) = scripted_connection([bind_reply(1, 50, "unauthenticated search account is disabled")]);
    let directory = Directory::with_connections([Ok(connection)]);

    let validation = config.validate(false, &directory);

    assert_eq!(validation.result, LOOKUP_BIND_ERROR);
    assert!(validation.detail.contains("ldap client"));
    assert!(validation.detail.contains("unauthenticated search account is disabled"));
    let wire = requests.lock().unwrap();
    let (message, bind_len) = ber::parse(&wire).unwrap();
    let bind = message.kids()[1].kids();
    assert_eq!(bind[1].text(), config.lookup_bind_dn);
    assert_eq!(bind[2].tag, 0x80);
    assert!(bind[2].content.is_empty());
    assert_eq!(&wire[bind_len..], reply(2, 0x42, &[]));
}

#[test]
fn username_lookup_distinguishes_an_absent_user_from_a_removed_search_base() {
    let mut config = configured_directory();
    config.user_dn_search_base_dist_names = vec![base_dn(PEOPLE)];
    let (mut empty_search, empty_requests) = scripted_connection([search_result(1, 0, "")]);
    let (mut removed_base, _) = scripted_connection([search_result(1, 32, "people subtree was removed")]);

    let missing = config.lookup_username(&mut empty_search, "alice").unwrap_err();
    let unavailable = config.lookup_username(&mut removed_base, "alice").unwrap_err();

    assert_eq!(missing.to_string(), "user DN not found for: alice");
    assert!(contains_request_value(&empty_requests.lock().unwrap(), "1.1"));
    assert!(unavailable.to_string().contains("for user DN search does not exist"));
    assert!(unavailable.to_string().contains(PEOPLE));
    assert!(unavailable.to_string().contains("people subtree was removed"));
}

#[test]
fn directory_search_preserves_the_reason_when_access_is_denied() {
    let mut config = configured_directory();
    config.user_dn_search_base_dist_names = vec![base_dn(PEOPLE)];
    config.group_search_base_dist_names = vec![base_dn(GROUPS)];
    let (mut user, _) = scripted_connection([search_result(1, 50, "user branch is private")]);
    let (mut groups, _) = scripted_connection([search_result(1, 50, "group branch is private")]);

    let user_error = config.lookup_username(&mut user, "alice").unwrap_err();
    let group_error = config.search_for_user_groups(&mut groups, "alice", ACCOUNT).unwrap_err();

    assert!(super::super::is_error_with_code(&user_error, 50));
    assert!(user_error.to_string().contains("user branch is private"));
    assert!(group_error.to_string().contains("group branch is private"));
    assert!(group_error.to_string().contains(ACCOUNT));
}

#[test]
fn group_lookup_does_not_send_a_request_when_no_group_filter_is_configured() {
    let (mut connection, requests) = scripted_connection([]);
    let config = Config::default();

    let groups = config.search_for_user_groups(&mut connection, "alice", ACCOUNT).unwrap();

    assert!(groups.is_empty());
    assert!(requests.lock().unwrap().is_empty());
}

#[test]
fn group_lookup_reports_an_invalid_dn_in_the_directory_response() {
    let mut config = configured_directory();
    config.group_search_base_dist_names = vec![base_dn(GROUPS)];
    let (mut connection, _) = scripted_connection([
        entry(1, "missing-attribute-value", &[]),
        search_result(1, 0, ""),
    ]);

    let error = config.search_for_user_groups(&mut connection, "alice", ACCOUNT).unwrap_err();

    assert!(error.to_string().contains("parse failure"));
    assert!(error.to_string().contains("missing-attribute-value"));
}

#[test]
fn validation_rejects_a_successful_base_search_without_a_base_entry() {
    let mut config = configured_directory();
    let (connection, _) = scripted_connection([bind_reply(1, 0, ""), search_result(2, 0, "")]);
    let directory = Directory::with_connections([Ok(connection)]);

    let validation = config.validate(false, &directory);

    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains(PEOPLE));
    assert!(validation.detail.contains("lookup failed"));
    assert!(validation.detail.contains("this should not happen for a base object search"));
}

#[test]
fn account_lookup_reports_bind_failure_ambiguity_and_group_search_failure() {
    let mut config = configured_directory();
    config.user_dn_search_base_dist_names = vec![base_dn(PEOPLE)];
    config.group_search_base_dist_names = vec![base_dn(GROUPS)];

    let (mut refused, _) = scripted_connection([bind_reply(1, 49, "invalid service account password")]);
    let (user, validation) = config.validate_lookup_conn(&mut refused, "alice");
    assert!(user.is_none());
    assert_eq!(validation.result, LOOKUP_BIND_ERROR);
    assert!(validation.detail.contains("invalid credentials"));

    let (mut ambiguous, _) = scripted_connection([
        bind_reply(1, 0, ""),
        entry(2, ACCOUNT, &[]),
        entry(2, "uid=alice,ou=Contractors,ou=People,dc=example,dc=net", &[]),
        search_result(2, 0, ""),
    ]);
    let (user, validation) = config.validate_lookup_conn(&mut ambiguous, "alice");
    assert!(user.is_none());
    assert_eq!(validation.result, USER_DN_LOOKUP_ERROR);
    assert!(validation.detail.contains("multiple DNs for alice"));

    let (mut unavailable_groups, _) = scripted_connection([
        bind_reply(1, 0, ""),
        entry(2, ACCOUNT, &[]),
        search_result(2, 0, ""),
        search_result(3, 32, "group base was removed"),
    ]);
    let (user, validation) = config.validate_lookup_conn(&mut unavailable_groups, "alice");
    assert!(user.is_none());
    assert_eq!(validation.result, GROUP_MEMBERSHIPS_LOOKUP_ERROR);
    assert!(validation.detail.contains("for group search does not exist"));
    assert!(validation.detail.contains(GROUPS));
}

#[test]
fn group_filter_treats_placeholder_text_in_the_username_as_literal() {
    let mut config = configured_directory();
    config.group_search_base_dist_names = vec![base_dn(GROUPS)];
    config.group_search_filter = "(&(memberUid=%s)(member=%d)(description=100% complete))".into();
    let (mut connection, requests) = scripted_connection([search_result(1, 0, "")]);
    let username = "inventory%d";

    let groups = config
        .search_for_user_groups(&mut connection, username, ACCOUNT)
        .unwrap();

    assert!(groups.is_empty());
    let requests = requests.lock().unwrap();
    assert!(contains_request_value(&requests, username));
    assert!(contains_request_value(&requests, ACCOUNT));
    assert!(contains_request_value(&requests, "100% complete"));
}
