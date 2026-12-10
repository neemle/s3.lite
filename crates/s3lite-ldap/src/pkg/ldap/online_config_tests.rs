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

#[path = "online_config_tests/lookup_search_tests.rs"]
mod lookup_search_tests;
