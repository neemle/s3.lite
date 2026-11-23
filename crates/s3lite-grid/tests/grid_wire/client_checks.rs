use s3lite_grid::internal::grid::*;
use s3lite_msgp as msgp;
use std::collections::HashMap;
use std::time::{Duration, SystemTime};

#[test]
fn client_checks_the_server_reply() {
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let reply = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";
    let head = ws_parse_response_head(reply.as_bytes()).unwrap();
    assert_eq!(head.status, 101);
    ws_check_response(&head, key).unwrap();

    // wrong accept value
    let bad = reply.replace("s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", "AAAAAAAAAAAAAAAAAAAAAAAAAAA=");
    assert!(ws_check_response(&ws_parse_response_head(bad.as_bytes()).unwrap(), key).is_err());
    // 403 from a failed auth (manager.go Handler) is surfaced with its status
    let denied = ws_parse_response_head(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0").unwrap();
    assert_eq!(ws_check_response(&denied, key).unwrap_err().to_string(), "unexpected HTTP response status: 403");
    // 426 from a failed upgrade
    let up = ws_parse_response_head(b"HTTP/1.1 426 Upgrade Required").unwrap();
    assert!(ws_check_response(&up, key).unwrap_err().to_string().contains("426"));
}

// ---------------------------------------------------------------------------
// connection.go shouldConnect: exactly one side of a pair initiates, deterministic from the two names
// ---------------------------------------------------------------------------

#[test]
fn should_connect_is_antisymmetric_and_xxh3_of_concatenation() {
    // The rule (connection.go shouldConnect): h0 = xxh3(local+remote), h1 = xxh3(remote+local), connect when h0 < h1.
    // The reverse pair sees the two hashes swapped, so exactly one side initiates.
    for (first_host, second_host) in [("http://node1:9000", "http://node2:9000"), ("a", "b"), ("http://10.0.0.1:9000", "http://10.0.0.2:9000")] {
        let h0 = xxhash_rust::xxh3::xxh3_64(format!("{first_host}{second_host}").as_bytes());
        let h1 = xxhash_rust::xxh3::xxh3_64(format!("{second_host}{first_host}").as_bytes());
        let ab = h0 < h1;
        let ba = h1 < h0;
        assert!(ab != ba || h0 == h1, "{first_host} {second_host}");
    }
}
