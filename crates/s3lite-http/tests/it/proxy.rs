//! A transport that takes the proxy from the environment: plain requests go to the proxy as they are, TLS ones through a
//! `CONNECT` tunnel. The environment is read by the process, so each set of variables is a child process.
use bytes::Bytes;
use s3lite_http::internal::http::{RoundTripper, Transport};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

pub(crate) const CASE: &str = "S3LITE_HTTP_TEST_PROXY_CASE";

fn read_head(connection: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        connection.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// The proxy answers by the host that is asked for.
fn serve(mut connection: TcpStream, seen: &mpsc::Sender<String>) -> Option<()> {
    let head = read_head(&mut connection)?;
    seen.send(head.clone()).ok()?;
    if head.starts_with("GET ") {
        return connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nrelayed").ok();
    }
    let answer: &[u8] = match head.split([' ', ':']).nth(1)? {
        "forbidden.test" => b"HTTP/1.1 403 Forbidden\r\n\r\n",
        "silent.test" => b"",
        "endless.test" => &[b'x'; 17 << 10],
        _ => b"HTTP/1.1 200 Connection established\r\n\r\n",
    };
    connection.write_all(answer).ok()?;
    if head.starts_with("CONNECT stalled.test") {
        // no handshake: wait until the client gives up
        connection.read_to_end(&mut Vec::new()).ok()?;
    }
    Some(())
}

fn proxy() -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen, heads) = mpsc::channel();
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            let seen = seen.clone();
            std::thread::spawn(move || serve(connection, &seen));
        }
    });
    (port, heads)
}

pub(crate) fn proxied() -> Transport {
    let mut transport = Transport::default();
    transport.proxy_from_environment = true;
    transport
}

pub(crate) async fn failure(transport: &Transport, url: &str) -> String {
    let request = http::Request::builder().uri(url).body(Bytes::new()).unwrap();
    let error = transport.round_trip(request).await.unwrap_err();
    format!("{error:#}")
}

async fn through_the_proxy(heads: mpsc::Receiver<String>) {
    let transport = proxied();
    let request = http::Request::builder().uri("http://plain.test/object").body(Bytes::new()).unwrap();
    assert_eq!(transport.round_trip(request).await.unwrap().into_body(), "relayed");
    let head = heads.recv().unwrap();
    assert!(head.starts_with("GET http://plain.test/object HTTP/1.1\r\n"), "{head}");
    assert!(head.to_ascii_lowercase().contains("proxy-authorization: basic dXNlcjpwdw==".to_ascii_lowercase().as_str()), "{head}");

    a_refused_tunnel_is_an_error(&transport, &heads).await;
    broken_tunnels_are_errors(&transport).await;
    a_handshake_behind_the_tunnel_is_bounded().await;
}

async fn a_refused_tunnel_is_an_error(transport: &Transport, heads: &mpsc::Receiver<String>) {
    let tunnel = failure(transport, "https://forbidden.test/").await;
    assert!(tunnel.contains("proxy CONNECT to forbidden.test:443 failed: HTTP/1.1 403 Forbidden"), "{tunnel}");
    let head = heads.recv().unwrap();
    assert!(head.starts_with("CONNECT forbidden.test:443 HTTP/1.1\r\nHost: forbidden.test:443\r\n"), "{head}");
    assert!(head.contains("Proxy-Authorization: Basic dXNlcjpwdw=="), "{head}");
}

async fn broken_tunnels_are_errors(transport: &Transport) {
    let silent = failure(transport, "https://silent.test/").await;
    assert!(silent.contains("unexpected EOF reading proxy CONNECT response"), "{silent}");
    let endless = failure(transport, "https://endless.test/").await;
    assert!(endless.contains("proxy CONNECT response too large"), "{endless}");
    let closed = failure(transport, "https://closed.test/").await;
    assert!(!closed.contains("CONNECT"), "the tunnel opened and the handshake failed: {closed}");
}

async fn a_handshake_behind_the_tunnel_is_bounded() {
    let mut impatient = proxied();
    impatient.tls_handshake_timeout = Duration::from_millis(200);
    let stalled = failure(&impatient, "https://stalled.test/").await;
    assert!(stalled.contains("net/http: TLS handshake timeout"), "{stalled}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proxy_child() {
    let Ok(case) = std::env::var(CASE) else { return };
    let (port, heads) = proxy();
    let scheme = if case == "https-proxy" { "https" } else { "http" };
    let address = format!("{scheme}://user:pw@127.0.0.1:{port}");
    // SAFETY: the only test of this process; the variables are read by the transport built below.
    unsafe {
        std::env::set_var("HTTP_PROXY", &address);
        std::env::set_var("HTTPS_PROXY", &address);
    }
    if case == "https-proxy" {
        let error = failure(&proxied(), "https://secure.test/").await;
        assert!(error.contains("proxy scheme \"https\" is not supported"), "{error}");
    } else {
        through_the_proxy(heads).await;
    }
    println!("checked {case}");
}

pub(crate) fn run_child(test: &str, case: &str) {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture", "--test-threads=1"]).env(CASE, case);
    for name in ["http_proxy", "https_proxy", "all_proxy", "no_proxy", "ALL_PROXY", "NO_PROXY", "REQUEST_METHOD"] {
        command.env_remove(name);
    }
    let result = command.output().unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    let errors = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success() && output.contains(&format!("checked {case}")), "{output}\n{errors}");
}

#[test]
fn requests_go_through_the_proxy_of_the_environment() {
    run_child("proxy::proxy_child", "http-proxy");
}

#[test]
fn a_proxy_that_speaks_tls_itself_is_not_supported() {
    run_child("proxy::proxy_child", "https-proxy");
}
