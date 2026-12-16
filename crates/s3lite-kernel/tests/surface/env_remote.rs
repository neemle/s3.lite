use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use s3lite_kernel::pkg::env::{get_env_value_from_http, lock_set_env, lookup_env};
use s3lite_kernel::pkg::envname::{drop_override, override_var};

/// Answers one request with `body`; returns the port and the request line received.
fn serve(body: &'static str) -> (u16, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut request = Vec::new();
        let mut chunk = [0u8; 1024];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = stream.read(&mut chunk).unwrap();
            assert!(read > 0, "the request ends with an empty line");
            request.extend_from_slice(&chunk[..read]);
        }
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        String::from_utf8_lossy(&request).lines().next().unwrap().to_string()
    });
    (port, server)
}

#[test]
fn the_lookup_key_replaces_the_one_of_the_endpoint_and_keeps_the_other_parameters() {
    let _lock = lock_set_env();
    let (port, server) = serve("value");
    let endpoint = format!("env://127.0.0.1:{port}/vars?a=1&key=old&b=2#fragment");
    assert_eq!(get_env_value_from_http(&endpoint, "NAME").unwrap().0, "value");
    assert_eq!(server.join().unwrap(), "GET /vars?a=1&b=2&key=NAME HTTP/1.1");
}

#[test]
fn a_broken_escape_in_the_credentials_is_refused_before_any_request() {
    let _lock = lock_set_env();
    for endpoint in ["env://%zz@127.0.0.1:1/vars", "env://user:%zz@127.0.0.1:1/vars"] {
        let error = get_env_value_from_http(endpoint, "NAME").unwrap_err();
        assert_eq!(error.to_string(), "invalid escape in environment endpoint credentials");
    }
}

#[test]
fn a_remote_value_with_a_nul_byte_is_refused() {
    const KEY: &str = "S3LITE_KERNEL_TEST_REMOTE_NUL";
    let _lock = lock_set_env();
    let (port, server) = serve("a\0b");
    override_var(KEY, Some(&format!("env://127.0.0.1:{port}/vars")));
    let outcome = lookup_env(KEY);
    drop_override(KEY);
    server.join().unwrap();
    assert_eq!(outcome.unwrap_err().to_string(), "environment value contains a NUL byte");
}
