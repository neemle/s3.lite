use super::*;

#[tokio::test]
async fn metrics_can_identify_a_root_token_by_its_subject() {
    let app = AppState::new();
    app.iam.active_cred.write().access_key = "metrics-root".into();
    app.iam.active_cred.write().secret_key = "metrics-unit-secret".into();
    app.cells.cfg.api_config.mu.write().root_access = true;
    let auth = AuthCtx::of(&app);
    install_request_auth(&app.iam);
    let authority = app.iam.request_auth.svc_get().unwrap();
    let expiry = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 600;
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS512),
        &serde_json::json!({ "sub": "metrics-root", "exp": expiry }),
        &jsonwebtoken::EncodingKey::from_secret(b"metrics-unit-secret"),
    )
    .unwrap();
    let mut headers = HeaderMap::new();
    headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
    let request = head(Method::GET, "/metrics", &headers);

    let (claims, groups, owner) = authority.metrics_request_authenticate(&auth, &Ctx::background(), &request).await.unwrap();
    assert_eq!(claims.unwrap().map()["sub"], "metrics-root");
    assert!(groups.is_empty() && owner);
}

struct LocalPeer;

#[async_trait::async_trait]
impl RoundTripper for LocalPeer {
    async fn round_trip_streaming(&self, _: ::http::Request<ReqBody>) -> anyhow::Result<::http::Response<ReqBody>> {
        unreachable!("auth proxy sends a buffered request")
    }

    async fn round_trip(&self, request: HttpRequest) -> anyhow::Result<HttpResponse> {
        assert_eq!(request.method(), Method::POST);
        if request.uri().path() == "/unavailable" {
            return Err(s3lite_ctx::CtxError::Canceled.into());
        }
        assert_eq!(request.uri(), "http://peer.test:9000/request");
        Ok(::http::Response::builder()
            .status(202)
            .header("x-peer", "peer.test")
            .body(request.into_body())?)
    }
}

#[tokio::test]
async fn routing_to_a_peer_preserves_the_reply_and_the_token_body() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let proxy = ProxyCtx { rt: app.host_ports(), ctx: &ctx };
    let endpoint = Endpoint {
        url: s3lite_urlkit::URL { host: "peer.test:9000".into(), ..Default::default() },
        ..Default::default()
    };
    let local = Endpoint { is_local: true, ..endpoint.clone() };
    *app.cells.rt.proxy_endpoints.write() = vec![
        ProxyEndpoint { endpoint: local, transport: None },
        ProxyEndpoint { endpoint, transport: Some(Arc::new(LocalPeer)) },
    ];
    let request = head(Method::POST, "/request", &HeaderMap::new());

    for index in [-1, 0, 2] {
        assert!(proxy_head_by_node_index(&proxy, &request, index, true).await.is_none());
    }
    let reply = proxy_head_by_node_index(&proxy, &request, 1, true).await.unwrap();
    assert_eq!(reply.status, 202);
    assert_eq!(reply.headers["x-peer"], "peer.test");
    assert!(reply.body.is_empty());

    let body = Bytes::from_static(b"request body");
    let (token, reply) = proxy_head_by_token(&proxy, &request, &body, "local-token", true).await;
    assert_eq!(token, "local-token");
    assert!(reply.is_none());
    let remote_token = format!("remote-token{}1", get_key_separator());
    let (token, reply) = proxy_head_by_token(&proxy, &request, &body, &remote_token, true).await;
    assert_eq!(token, "remote-token");
    assert_eq!(reply.unwrap().body, body);

    let unavailable = head(Method::POST, "/unavailable", &HeaderMap::new());
    assert!(proxy_head_by_node_index(&proxy, &unavailable, 1, true).await.is_none());
    let (_, reply) = proxy_head_by_token(&proxy, &unavailable, &body, &remote_token, true).await;
    assert!(reply.unwrap().status >= 400);
}
