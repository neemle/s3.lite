use super::*;

#[tokio::test]
async fn fallback_sends_the_ported_not_found_response_and_retains_the_base_context() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let ctx = Ctx::background().child();
    server.use_base_context(&ctx).use_read_header_timeout(Duration::from_secs(2));
    server.use_fallback(super::super::super::not_found_fallback());
    server.http_server.get_mut().max_header_bytes = 4096;
    let running = launch(&server, &listener).await;
    let reply = listener.exchange(GET).await;
    assert!(reply.starts_with("HTTP/1.1 404 ") && reply.ends_with("404 page not found\n"));
    assert!(reply.contains("content-type: text/plain; charset=utf-8\r\n"));
    stop(&server, running).await;
    ctx.cancel();
}

#[tokio::test]
async fn alpn_http2_routes_normally_and_exposes_tls_state_in_callbacks() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let config = ServerTlsConfig {
        certificate: Some(server_certificate()),
        alpn_protocols: vec!["h2".into()],
        ..Default::default()
    };
    server.use_tls_config(Some(config)).use_fallback(Router::new().fallback(|request: Request<Body>| async move {
        let meta = request.extensions().get::<ConnMeta>().unwrap();
        assert_eq!(meta.tls.as_ref().unwrap().negotiated_protocol, "h2");
        assert_eq!(meta.take_upgrade().err().unwrap().to_string(), "http: HTTP/2 connections cannot be upgraded");
        "h2 response"
    }));
    let (active, mut recorded) = mpsc::unbounded_channel();
    server.http_server.get_mut().conn_state = Some(Arc::new(move |connection, state| {
        if state == ConnState::StateActive {
            let _ = active.send(connection.downcast_ref::<s3lite_tlskit::TlsConnInfo>().unwrap().server_name.clone());
        }
    }));
    let running = launch(&server, &listener).await;
    let client = tls_connector(true).connect("node1".try_into().unwrap(), listener.open()).await.unwrap();
    let request = http2_request(client, "https://node1/item");
    let (status, content) = tokio::time::timeout(Duration::from_secs(2), request).await.unwrap();
    assert_eq!(status, http::StatusCode::OK);
    assert_eq!(content, "h2 response");
    assert_eq!(recorded.try_recv().unwrap(), "node1");
    stop(&server, running).await;
}

#[tokio::test]
async fn prior_knowledge_http2_accepts_requests_on_a_plain_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::super::not_found_fallback());
    let running = launch(&server, &listener).await;
    let request = http2_request(listener.open(), "http://node1/item");
    let (status, body) = tokio::time::timeout(Duration::from_secs(2), request).await.unwrap();
    assert_eq!(status, http::StatusCode::NOT_FOUND);
    assert_eq!(body, "404 page not found\n");
    stop(&server, running).await;
}

#[tokio::test]
async fn a_protocol_switch_hands_the_buffered_and_live_stream_to_the_handler() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    let (record, mut received) = mpsc::unbounded_channel();
    server.use_fallback(Router::new().fallback(move |request: Request<Body>| {
        let record = record.clone();
        async move {
            let meta = request.extensions().get::<ConnMeta>().unwrap();
            record.send((meta.take_upgrade().unwrap(), meta.conn_ctx.clone())).ok().unwrap();
            switching_protocols()
        }
    }));
    let running = launch(&server, &listener).await;
    let mut upstream = listener.open();
    let head = "GET /grid HTTP/1.1\r\nHost: gateway\r\nConnection: upgrade\r\n";
    let request = format!("{head}Upgrade: websocket\r\nExpect: 100-continue\r\n\r\nfirst");
    upstream.write_all(request.as_bytes()).await.unwrap();
    let (handover, ctx) = tokio::time::timeout(Duration::from_secs(2), received.recv()).await.unwrap().unwrap();
    let mut handed = tokio::time::timeout(Duration::from_secs(2), handover).await.unwrap().unwrap();
    assert_eq!(handed.buffered, b"first");
    assert!(!ctx.is_cancelled());
    handed.io.write_all(b"after upgrade").await.unwrap();
    drop(handed);
    let response = read_reply(&mut upstream).await;
    assert!(response.starts_with("HTTP/1.1 101 ") && response.ends_with("after upgrade"), "{response:?}");
    assert!(ctx.is_cancelled());
    stop(&server, running).await;
}

#[tokio::test]
async fn a_plain_http_request_on_the_tls_listener_is_reported_without_serving_it() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::super::not_found_fallback());
    server.use_tls_config(Some(ServerTlsConfig { certificate: Some(server_certificate()), ..Default::default() }));
    let (log, mut logged) = mpsc::unbounded_channel();
    server.use_custom_logger(Arc::new(move |line| {
        let _ = log.send(line.to_owned());
    }));
    let running = launch(&server, &listener).await;
    let reply = listener.exchange(GET).await;
    assert!(reply.starts_with("HTTP/1.0 400 ") && reply.contains("HTTP request to an HTTPS server"));
    let line = tokio::time::timeout(Duration::from_secs(2), logged.recv()).await.unwrap().unwrap();
    assert!(line.contains(PEER) && line.contains("first record does not look like a TLS handshake"));
    assert_eq!(server.get_request_count(), 0);
    stop(&server, running).await;
}

#[tokio::test]
async fn a_handshake_error_is_reported_for_certificate_selection_and_verification() {
    let missing = ServerTlsConfig {
        get_certificate: Some(Arc::new(|_| Err(anyhow!("no certificate for node1")))),
        ..Default::default()
    };
    let unknown_issuer = ServerTlsConfig { certificate: Some(server_certificate()), ..Default::default() };
    for (config, expected) in [(missing, "no certificate for node1"), (unknown_issuer, "UnknownCA")] {
        let listener = MemoryListener::new();
        let mut server = new_server(vec![BIND.into()]);
        server.use_fallback(super::super::super::not_found_fallback()).use_tls_config(Some(config));
        let (report, mut errors) = mpsc::unbounded_channel();
        server.use_custom_logger(Arc::new(move |error| {
            let _ = report.send(error.to_owned());
        }));
        let running = launch(&server, &listener).await;
        let connector = tls_connector(false);
        let result = connector.connect("node1".try_into().unwrap(), listener.open()).await;
        assert!(result.is_err());
        let error = tokio::time::timeout(Duration::from_secs(2), errors.recv()).await.unwrap().unwrap();
        assert!(error.contains(expected), "{error}");
        stop(&server, running).await;
    }
}

#[tokio::test]
async fn an_idle_peer_and_malformed_http1_request_both_end_the_connection() {
    let listener = MemoryListener::new();
    let mut server = new_server(vec![BIND.into()]);
    server.use_fallback(super::super::super::not_found_fallback()).use_idle_timeout(Duration::from_millis(15));
    let running = launch(&server, &listener).await;
    let mut silent = listener.open();
    assert!(read_reply(&mut silent).await.is_empty());
    let reply = listener.exchange(b"GET /item HTTP/1.1\r\ninvalid-header\r\n\r\n").await;
    assert!(reply.starts_with("HTTP/1.1 400 "), "{reply:?}");
    stop(&server, running).await;
}

#[test]
fn detached_request_metadata_has_contexts_without_claiming_peer_or_tls_information() {
    let meta = ConnMeta::detached();
    assert!(meta.remote.is_empty());
    assert!(meta.tls.is_none());
    assert!(!meta.conn_ctx.is_cancelled() && !meta.req_ctx.is_cancelled());
    meta.log("request did not arrive on a server connection");
}
