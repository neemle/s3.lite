//! The server's handling of its connections past the usual exchange: peers of a dual-stack listener, a taken-over
//! connection, data that arrives after the server is done, HTTP/2 without TLS and a body it gives up on.
use crate::common::{app, reply, serve};
use s3lite_ctx::Ctx;
use s3lite_http::internal::http as x;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

async fn text_until_closed(stream: &mut TcpStream) -> String {
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut out)).await.unwrap().unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn a_mapped_ipv4_peer_of_a_dual_stack_listener_reads_as_ipv4() {
    let mut server = x::new_server(vec!["[::]:0".to_string()]);
    server.use_fallback(app(|request| async move {
        reply(200, &request.extensions().get::<x::ConnMeta>().unwrap().remote)
    }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let port = server.listener.lock().as_ref().unwrap().addrs()[0].port();
    tokio::spawn(run());
    for (dial, peer) in [("127.0.0.1", "127.0.0.1:"), ("[::1]", "[::1]:")] {
        let mut stream = TcpStream::connect(format!("{dial}:{port}")).await.unwrap();
        stream.write_all(b"GET / HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n").await.unwrap();
        let answer = text_until_closed(&mut stream).await;
        let local = stream.local_addr().unwrap().port();
        assert!(answer.ends_with(&format!("{peer}{local}")), "{answer}");
    }
}

#[tokio::test]
async fn a_taken_over_connection_is_read_and_written_by_the_handler() {
    let (_server, address) = serve(app(|request| async move {
        let armed = request.extensions().get::<x::ConnMeta>().cloned().unwrap().take_upgrade().unwrap();
        tokio::spawn(async move {
            let mut upgraded = armed.await.unwrap();
            let mut word = [0u8; 4];
            upgraded.io.read_exact(&mut word).await.unwrap();
            upgraded.io.write_all(&word).await.unwrap();
            upgraded.io.flush().await.unwrap();
        });
        let switch = axum::response::Response::builder().status(101).header("connection", "upgrade").header("upgrade", "echo");
        switch.body(axum::body::Body::empty()).unwrap()
    }))
    .await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\nHost: h\r\nConnection: upgrade\r\nUpgrade: echo\r\n\r\n").await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    stream.write_all(b"ping").await.unwrap();
    assert_eq!(text_until_closed(&mut stream).await, "ping");
}

/// A server that tells when it is done with a connection.
async fn serve_telling_closed() -> (Arc<x::Server>, std::net::SocketAddr, tokio::sync::mpsc::UnboundedReceiver<()>) {
    let (closed, when_closed) = tokio::sync::mpsc::unbounded_channel();
    let mut server = x::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(app(|_| async { reply(200, "done") }));
    server.http_server.get_mut().conn_state = Some(Arc::new(move |_connection: &dyn std::any::Any, state| {
        if state == x::ConnState::StateClosed {
            let _ = closed.send(());
        }
    }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |address: &str, error: &anyhow::Error| panic!("listen {address}: {error}")).await.unwrap();
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    tokio::spawn(run());
    (server, address, when_closed)
}

#[tokio::test]
async fn what_a_client_still_sends_after_the_server_is_done_is_taken_without_a_reset() {
    let (_server, address, mut when_closed) = serve_telling_closed().await;
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\nHost: h\r\nConnection: close\r\n\r\n").await.unwrap();
    let answer = text_until_closed(&mut stream).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    stream.write_all(&[b'x'; 4096]).await.unwrap();
    stream.shutdown().await.unwrap();
    tokio::time::timeout(Duration::from_secs(30), when_closed.recv()).await.unwrap().unwrap();
    assert_eq!(stream.take_error().unwrap().map(|error| error.kind()), None);
}

#[tokio::test]
async fn http2_without_tls_carries_an_answer_of_many_frames() {
    use http_body_util::BodyExt;
    let (_server, address) = serve(app(|_| async { reply(200, &"y".repeat(1 << 20)) })).await;
    let io = hyper_util::rt::TokioIo::new(TcpStream::connect(address).await.unwrap());
    let handshake = hyper::client::conn::http2::handshake::<_, _, http_body_util::Empty<bytes::Bytes>>(hyper_util::rt::TokioExecutor::new(), io);
    let (mut sender, connection) = handshake.await.unwrap();
    tokio::spawn(connection);
    let request = hyper::Request::builder().uri("http://h/").body(http_body_util::Empty::new()).unwrap();
    let body = sender.send_request(request).await.unwrap().into_body().collect().await.unwrap().to_bytes();
    assert_eq!(body.len(), 1 << 20);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unread_body_past_what_the_server_drains_does_not_cost_the_client_its_answer() {
    let (_server, address) = serve(app(|_| async { reply(403, "no") })).await;
    let stream = TcpStream::connect(address).await.unwrap();
    let (mut incoming, mut outgoing) = stream.into_split();
    const LENGTH: usize = 257 << 20;
    let sending = tokio::spawn(async move {
        let head = format!("PUT / HTTP/1.1\r\nHost: h\r\nContent-Length: {LENGTH}\r\n\r\n");
        outgoing.write_all(head.as_bytes()).await?;
        let block = vec![0u8; 1 << 20];
        for _ in 0..LENGTH / block.len() {
            outgoing.write_all(&block).await?;
        }
        outgoing.shutdown().await
    });
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(60), incoming.read_to_end(&mut out)).await.unwrap();
    assert!(out.starts_with(b"HTTP/1.1 403"), "{}", String::from_utf8_lossy(&out));
    // whether the whole body still went out depends on when the server closed
    let _ = sending.await.unwrap();
}
