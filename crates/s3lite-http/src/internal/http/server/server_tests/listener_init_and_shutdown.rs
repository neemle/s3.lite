use super::*;

#[tokio::test]
async fn initialization_keeps_successful_listeners_and_reports_only_failed_addresses() {
    let server = new_server(vec!["192.0.2.9:9000".into(), BIND.into()]);
    assert_eq!(server.shutdown().unwrap_err().to_string(), "http: Server closed");
    let listener = MemoryListener::new();
    let reported = std::sync::Mutex::new(Vec::new());
    let initialized = server
        .initialize_with_listener(
            &Ctx::background(),
            |address, error| {
                reported.lock().unwrap().push((address.to_owned(), error.to_string()));
            },
            &listener,
        )
        .await;
    assert!(initialized.is_ok());
    assert_eq!(reported.into_inner().unwrap(), [("192.0.2.9:9000".to_owned(), "address unavailable".to_owned())]);
    assert_eq!(server.listener.lock().as_ref().unwrap().addr(), BIND.parse::<std::net::SocketAddr>().unwrap());
    server.shutdown().unwrap();
    assert!(listener.0.ctx_done_ch.is_cancelled());
    assert_eq!(server.shutdown().unwrap_err().to_string(), "http: Server closed");
}

#[tokio::test]
async fn serve_reports_missing_handler_and_unusable_tls_configuration() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let running = launch(&server, &listener).await;
    let result = running.await.unwrap();
    assert_eq!(result.unwrap_err().to_string(), "http: nil Handler");
    server.use_fallback(super::super::super::not_found_fallback());
    server.use_tls_config(Some(ServerTlsConfig::default()));
    let running = launch(&server, &listener).await;
    let result = running.await.unwrap();
    assert!(result.unwrap_err().to_string().contains("neither certificate nor get_certificate"));
}

#[test]
fn server_options_update_the_configuration_used_to_serve_requests() {
    let mut server = new_server(vec![BIND.into()]);
    let ctx = Ctx::background().child();
    server
        .use_idle_timeout(Duration::from_secs(12))
        .use_read_timeout(Duration::from_secs(8))
        .use_read_header_timeout(Duration::from_secs(3))
        .use_write_timeout(Duration::from_secs(10))
        .use_tcp_options(TCPOptions { idle_timeout: Duration::from_secs(40), ..Default::default() })
        .use_base_context(&ctx);
    let configured = server.http_server.lock();
    assert_eq!(configured.idle_timeout, Duration::from_secs(12));
    assert_eq!(configured.read_timeout, Duration::from_secs(8));
    assert_eq!(configured.read_header_timeout, Duration::from_secs(3));
    assert_eq!(configured.write_timeout, Duration::from_secs(10));
    assert_eq!(server.tcp_options.idle_timeout, Duration::from_secs(40));
    let token = configured.base_context.as_ref().unwrap()();
    assert!(!token.is_cancelled());
    ctx.cancel();
    assert!(token.is_cancelled());
}

#[tokio::test]
async fn http_dispatches_claimed_surfaces_before_the_front_service() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let ops = Router::new().route("/ops/readiness", get(|| async { "ready" }));
    let filter: super::super::super::ClaimFn = Arc::new(|_, _, headers| headers.contains_key("x-ops-route"));
    let (trust, _) = SourceTrust::lookup("none");
    server
        .use_fallback(super::super::super::not_found_fallback())
        .use_surfaces(vec![Surface::filtered("ops", &["/ops/"], filter, ops)])
        .use_source_trust(Arc::new(trust))
        .use_front_service(Arc::new(Front));
    let running = launch(&server, &listener).await;
    let request = b"GET /ops/readiness HTTP/1.1\r\nHost: gateway\r\nx-ops-route: on\r\nConnection: close\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 200 ") && reply.ends_with("ready"), "{reply:?}");
    let reply = listener.exchange(b"GET /ops/readiness HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n").await;
    assert!(reply.ends_with("front response"));
    let reply = listener.exchange(b"GET /front-panic HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n").await;
    assert!(reply.starts_with("HTTP/1.1 500 "));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn fallback_rejects_unknown_expectations_and_closes_after_an_unread_body() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(Router::new().fallback(|| async { "reply without reading the upload" }));
    let running = launch(&server, &listener).await;
    let cases = [
        ("another-token", "417 Expectation Failed", ""),
        ("100-continue", "200 OK", "reply without reading the upload"),
    ];
    for (expect, status, body) in cases {
        let request =
            format!("POST /object HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\nExpect: {expect}\r\n\r\n");
        let reply = listener.exchange(request.as_bytes()).await;
        assert!(reply.starts_with(&format!("HTTP/1.1 {status}\r\n")), "{reply:?}");
        assert!(reply.contains("connection: close\r\n"));
        assert_eq!(reply.split_once("\r\n\r\n").unwrap().1, body);
    }
    stop(&server, running).await;
}

#[tokio::test]
async fn a_zero_length_upload_with_expect_does_not_close_the_http1_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(Router::new().fallback(|| async { "received" }));
    let running = launch(&server, &listener).await;
    let io = hyper_util::rt::TokioIo::new(listener.open());
    let (mut send, connection) = hyper::client::conn::http1::handshake(io).await.unwrap();
    let driving = tokio::spawn(connection);
    for key in ["/one", "/two"] {
        let request = Request::put(key)
            .header("host", "gateway")
            .header("expect", "100-continue")
            .header("content-length", 0)
            .body(http_body_util::Empty::<Bytes>::new())
            .unwrap();
        let response = tokio::time::timeout(Duration::from_secs(2), send.send_request(request)).await.unwrap().unwrap();
        assert_eq!(response.status(), 200);
        assert!(!response.headers().contains_key("connection"));
        assert_eq!(response.into_body().collect().await.unwrap().to_bytes(), "received");
    }
    drop(send);
    driving.await.unwrap().unwrap();
    stop(&server, running).await;
}

#[tokio::test]
async fn fallback_reads_request_body_and_logs_panics_before_returning_500() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let received = lines.clone();
    server.use_custom_logger(Arc::new(move |line| received.lock().unwrap().push(line.to_owned())));
    server.use_fallback(Router::new().fallback(|request: Request<Body>| async move {
        assert_ne!(request.uri().path(), "/broken", "fallible fallback");
        axum::body::to_bytes(request.into_body(), 1024).await.unwrap()
    }));
    let running = launch(&server, &listener).await;
    let request = concat!(
        "POST /object HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\n",
        "Expect: 100-continue\r\nConnection: close\r\n\r\ndata"
    );
    let reply = listener.exchange(request.as_bytes()).await;
    assert!(reply.contains("HTTP/1.1 200 ") && reply.ends_with("data"), "{reply:?}");
    let request = b"GET /broken HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 500 ") && reply.ends_with("Internal Server Error\n"));
    assert!(lines.lock().unwrap().iter().any(|line| line.contains("panic serving") && line.contains("/broken")));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn the_default_listener_reports_an_invalid_address_without_opening_a_socket() {
    let server = new_server(vec!["127.0.0.1:invalid-port".into()]);
    let reported = std::sync::Mutex::new(Vec::new());
    let result = server
        .initialize(&Ctx::background(), |address, _error| reported.lock().unwrap().push(address.to_owned()))
        .await;
    assert_eq!(result.err().unwrap().to_string(), "no available interface found");
    assert_eq!(reported.into_inner().unwrap(), ["127.0.0.1:invalid-port"]);
}

#[tokio::test]
async fn front_service_refuses_an_unsupported_expectation_without_calling_the_handler() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::super::not_found_fallback()).use_front_service(Arc::new(Front));
    let running = launch(&server, &listener).await;
    let request = b"POST /item HTTP/1.1\r\nHost: gateway\r\nContent-Length: 4\r\nExpect: later\r\n\r\n";
    let reply = listener.exchange(request).await;
    assert!(reply.starts_with("HTTP/1.1 417 ") && reply.contains("connection: close\r\n"), "{reply:?}");
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn after_shutdown_existing_connections_receive_unavailable_for_every_service() {
    for service in ["surface", "front", "fallback"] {
        let listener = MemoryListener::new();
        let mut server = new_server(vec![BIND.into()]);
        server.use_fallback(super::super::super::not_found_fallback());
        match service {
            "surface" => {
                let routes = Router::new().route("/missing", get(|| async { "surface" }));
                server.use_surfaces(vec![Surface::new("test-surface", &["/missing"], routes)]);
            }
            "front" => {
                server.use_front_service(Arc::new(Front));
            }
            _ => {}
        }
        let (new, mut accepted) = mpsc::unbounded_channel();
        server.http_server.get_mut().conn_state = Some(Arc::new(move |_, state| {
            if state == ConnState::StateNew {
                let _ = new.send(());
            }
        }));
        let running = launch(&server, &listener).await;
        let mut stream = listener.open();
        tokio::time::timeout(Duration::from_secs(2), accepted.recv()).await.unwrap().unwrap();
        stop(&server, running).await;
        stream.write_all(GET).await.unwrap();
        let reply = read_reply(&mut stream).await;
        assert!(reply.starts_with("HTTP/1.1 503 ") && reply.contains("retry-after: 60\r\n"), "{service}: {reply:?}");
    }
}
