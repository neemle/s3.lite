use super::{WebhookArgs, certificate_tls_settings, connect, post, resolve};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};

#[test]
fn the_webhook_probe_reports_an_endpoint_that_refuses_the_connection() {
    let address: SocketAddr = "127.0.0.1:1".parse().unwrap();

    let failure = connect(address).unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "unexpected probe failure: {failure}");
}

// The endpoint answers once with a 202, which is what the target treats as delivered; the real reqwest transport of
// the target must read that status and drain the body.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_webhook_post_returns_the_status_of_the_endpoint() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0u8; 4096];
        let _ = socket.read(&mut request);
        socket.write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\n\r\n").unwrap();
        let _ = socket.flush();
    });

    let status = post(reqwest::Client::new()
        .post(format!("http://{address}/notifications"))
        .json(&serde_json::json!({ "event": "s3:ObjectCreated:Put" })))
        .unwrap();
    server.join().unwrap();

    assert_eq!(status, reqwest::StatusCode::ACCEPTED);
}

// The host of a configured endpoint that no resolver answers for: the resolve of the target reports the resolver error,
// and it stays an io error on the way out so the caller can still tell what kind of failure it was.
#[test]
fn the_webhook_resolve_reports_a_host_that_does_not_resolve() {
    let failure = resolve("no-such-webhook-endpoint.invalid:80").unwrap_err();

    assert!(failure.downcast_ref::<std::io::Error>().is_some(), "the resolver error must reach the caller as its own io error: {failure}");
}

// The endpoint refuses the connection: the post of the target reports the transport error instead of a status, which is
// what makes the target keep the event and retry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_webhook_post_reports_an_endpoint_that_refuses_the_connection() {
    let failure = post(reqwest::Client::new().post("http://127.0.0.1:1/notifications")).unwrap_err();

    assert!(crate::pkg::net::is_conn_refused_err(&failure), "unexpected post failure: {failure}");
}

// The settings of a target with a client identity hand the certificate pair of the configured files to the handshake.
#[test]
fn the_webhook_tls_settings_offer_the_configured_client_certificate() {
    let args = WebhookArgs {
        client_cert: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt").into(),
        client_key: concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key").into(),
        ..Default::default()
    };

    let settings = certificate_tls_settings(&args).unwrap();

    let offered = (settings.get_client_certificate.unwrap())().unwrap();
    let expected = crate::internal::config::load_x509_key_pair(&args.client_cert, &args.client_key).unwrap();
    assert_eq!(offered.certificate, expected.certificate);
}
