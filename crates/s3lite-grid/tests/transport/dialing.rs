//! How a manager dials: over TLS, to servers that do not answer, to addresses that cannot be dialled.
use crate::support::{FakeServer, TIMEOUT, install_crypto_provider, options, read_head, should_connect};
use s3lite_grid::internal::grid::{
    ContextDialer, DEBUG_SHUTDOWN, FLAG_CR_CXXH3, FLAG_EOF, Flags, Message, NetConn, NetDialer,
    OP_REQUEST, OP_RESPONSE, Receiver, STATE_CONNECTED, Sender, connect_ws, dummy_new_token,
    new_manager,
};
use s3lite_grid::internal::grid::handlers::{HANDLER_TEST, Requester};
use super::support::{connection, manager, stream};
use base64::Engine as _;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manager_dials_a_tls_server_whose_certificate_it_trusts() {
    let server = FakeServer::start_tls().await;
    let config = FakeServer::trusting_client_config();
    let dial_config = config.clone();
    let manager = server.manager_dialing(move |options| options.dialer = Some(connect_ws(None, Arc::new(dummy_new_token), Some(dial_config))));
    let mut fake = server.accept_connected().await;
    let connection = manager.connection(&server.host).unwrap();
    tokio::time::timeout(TIMEOUT, connection.wait_for_connect(Ctx::background())).await.expect("connected").unwrap();
    // an https peer is a secure one: its messages carry no checksum
    let call = {
        let connection = connection.clone();
        tokio::spawn(async move { connection.request(Ctx::background(), HANDLER_TEST, b"over tls").await })
    };
    let request = fake.next(|message| message.op == OP_REQUEST).await;
    assert_eq!(request.flags & FLAG_CR_CXXH3, Flags(0));
    fake.send(Message { op: OP_RESPONSE, mux_id: request.mux_id, flags: FLAG_EOF, payload: Some(b"ok".to_vec()), ..Default::default() }).await;
    assert_eq!(call.await.unwrap().unwrap(), b"ok");
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tls_server_that_is_not_trusted_is_never_connected_to() {
    let server = FakeServer::start_tls().await;
    // the default client configuration trusts the system roots, which do not include the CA of the fixtures
    let manager = server.manager_dialing(|_| {});
    let connection = manager.connection(&server.host).unwrap();
    let attempt = tokio::time::timeout(TIMEOUT, server.listener.accept()).await.expect("dialled").unwrap().0;
    drop(attempt);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(connection.state(), STATE_CONNECTED);

    // a configuration with another root: the handshake fails as well
    let other = FakeServer::start_tls().await;
    install_crypto_provider();
    let empty = Arc::new(rustls::ClientConfig::builder().with_root_certificates(rustls::RootCertStore::empty()).with_no_client_auth());
    let manager = other.manager_dialing(move |options| options.dialer = Some(connect_ws(None, Arc::new(dummy_new_token), Some(empty))));
    let connection = manager.connection(&other.host).unwrap();
    let (tcp, _) = tokio::time::timeout(TIMEOUT, other.listener.accept()).await.expect("dialled").unwrap();
    drop(tcp);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(connection.state(), STATE_CONNECTED);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_never_answers_the_upgrade_is_given_up_on_and_a_closed_context_ends_the_dial() {
    let server = FakeServer::start().await;
    let context = Ctx::background().child();
    let manager = server.manager_dialing_in(context.clone(), |_| {});
    let connection = manager.connection(&server.host).unwrap();
    // accept the TCP connection and say nothing: the dial times out after two seconds and the manager dials again
    let (silent, _) = tokio::time::timeout(TIMEOUT, server.listener.accept()).await.expect("dialled").unwrap();
    let (again, _) = tokio::time::timeout(Duration::from_secs(8), server.listener.accept()).await.expect("dialled again").unwrap();
    assert_ne!(connection.state(), STATE_CONNECTED);
    // the context of the manager ends a dial that is in flight
    context.cancel();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop((silent, again));
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn addresses_that_cannot_be_dialled_are_retried() {
    // nothing listens on this port any more
    let gone = FakeServer::start().await;
    let host = gone.host.clone();
    drop(gone);
    let dialer = NetDialer;
    for custom in [true, false] {
        let local = format!("http://refused-{custom}:9000");
        let host = host.clone();
        let local_name = (0..10_000).map(|n| format!("{local}-{n}")).find(|candidate| should_connect(candidate, &host)).unwrap();
        let mut manager_options = options(&local_name, vec![local_name.clone(), host.clone()]);
        let dial = if custom { Some(dialer.dial_context()) } else { None };
        manager_options.dialer = Some(connect_ws(dial, Arc::new(dummy_new_token), None));
        let manager = new_manager(Ctx::background(), manager_options).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_ne!(manager.connection(&host).unwrap().state(), STATE_CONNECTED);
        manager.debug_msg(DEBUG_SHUTDOWN, &[]);
    }

    // a host that is no URL at all
    let bad = "http://bad host:9000".to_string();
    let local_name = (0..10_000).map(|n| format!("http://local-{n}:9000")).find(|candidate| should_connect(candidate, &bad)).unwrap();
    let manager = new_manager(Ctx::background(), options(&local_name, vec![local_name.clone(), bad.clone()])).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(manager.connection(&bad).unwrap().state(), STATE_CONNECTED);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

async fn assert_upgrade_reply_is_a_failed_attempt(reply: Vec<u8>) {
    let server = FakeServer::start().await;
    let manager = server.manager_dialing(|_| {});
    let (mut stream, _) = tokio::time::timeout(TIMEOUT, server.listener.accept()).await.expect("dialled").unwrap();
    read_head(&mut stream).await;
    tokio::io::AsyncWriteExt::write_all(&mut stream, &reply).await.unwrap();
    drop(stream);
    // the next attempt follows: the manager survived the answer
    let _next = tokio::time::timeout(Duration::from_secs(8), server.listener.accept()).await.expect("dialled again").unwrap();
    assert_ne!(manager.connection(&server.host).unwrap().state(), STATE_CONNECTED);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}

// The answers to the upgrade request that a dialled server may give instead of 101; each is a failed attempt, and the
// manager dials again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upgrade_answers_that_are_not_an_upgrade_are_failed_attempts() {
    let replies: Vec<Vec<u8>> = vec![
        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"HTTP/1.0 101 Switching Protocols\r\n\r\n".to_vec(),
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: wrong\r\n\r\n".to_vec(),
        b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: x\r\n\r\n".to_vec(),
        b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: x\r\n\r\n".to_vec(),
        b"HTTP/1.1 abc Nope\r\n\r\n".to_vec(),
        b"HTTP/1.1 101 Switching Protocols\r\nthis header has no colon\r\n\r\n".to_vec(),
        vec![0xff, 0xfe, b'\r', b'\n', b'\r', b'\n'],
        vec![b'x'; 70_000],
        vec![],
    ];
    let mut attempts = vec![];
    for reply in replies {
        attempts.push(tokio::spawn(assert_upgrade_reply_is_a_failed_attempt(reply)));
    }
    for attempt in attempts {
        attempt.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_name_that_cannot_be_verified_is_dialled_but_never_connected_to() {
    install_crypto_provider();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // a label of 64 characters is no DNS name: the name is refused before the TLS handshake starts
    let remote = format!("https://{}.test:{port}", "a".repeat(64));
    let local = (0..10_000).map(|n| format!("https://local-{n}:9000")).find(|candidate| should_connect(candidate, &remote)).unwrap();
    let dialer = ContextDialer(Arc::new(move |_ctx: Ctx, _network: String, _address: String| {
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
            let connection: NetConn = Box::new(stream);
            Ok(connection)
        })
    }));
    let mut manager_options = options(&local, vec![local.clone(), remote.clone()]);
    manager_options.dialer = Some(connect_ws(Some(dialer), Arc::new(dummy_new_token), Some(FakeServer::trusting_client_config())));
    let manager = new_manager(Ctx::background(), manager_options).unwrap();
    let connection = manager.connection(&remote).unwrap();
    let (tcp, _) = tokio::time::timeout(TIMEOUT, listener.accept()).await.expect("dialled").unwrap();
    drop(tcp);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_ne!(connection.state(), STATE_CONNECTED);
    manager.debug_msg(DEBUG_SHUTDOWN, &[]);
}
