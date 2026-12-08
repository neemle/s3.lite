use super::*;
use bytes::Bytes;
use http_body_util::BodyExt;
use s3lite_http::internal::handlers::{ForwardTransport, Forwarder};
use s3lite_services::admin_types::PeerInfo;
use s3lite_services::cmd::{AppState, install_site_replication, site_replication_system};
use std::sync::Arc;
use tower::ServiceExt;

#[test]
fn the_upload_id_names_the_deployment_that_started_it() {
    let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("deployment-1.6f1a-uuid");
    assert_eq!(deployment_of(&id).as_deref(), Some("deployment-1"));
}

#[test]
fn an_upload_id_that_is_not_ours_names_no_deployment() {
    assert_eq!(deployment_of("not base64 at all!"), None);
    assert_eq!(
        deployment_of(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("nodots")),
        None
    );
}

#[test]
fn hop_by_hop_headers_do_not_travel_back() {
    let mut headers = HeaderMap::new();
    headers.insert("connection", "close".parse().unwrap());
    headers.insert("content-length", "3".parse().unwrap());
    headers.insert("etag", "\"x\"".parse().unwrap());
    let kept = without_hop_headers(headers);
    assert!(kept.contains_key("etag") && !kept.contains_key("connection"));
    assert_eq!(kept["content-length"], "3");
}

#[test]
fn a_chunked_message_does_not_keep_a_declared_length() {
    let headers = crate::doubles_tests::headers(&[("transfer-encoding", "chunked"), ("content-length", "3")]);

    assert!(without_hop_headers(headers).is_empty());
}

#[test]
fn current_behavior_pending_dos_182_forwards_a_header_named_by_connection() {
    let headers = crate::doubles_tests::headers(&[
        ("connection", "x-hop-note"),
        ("x-hop-note", "upstream only"),
    ]);

    let forwarded = without_hop_headers(headers);

    assert_eq!(forwarded["x-hop-note"], "upstream only");
}

fn upload_part(body: Body) -> (Request, Call) {
    let deployment = "east.abe1042c-d31a-43a7-91e2-656f6bd5ea2c";
    let upload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(deployment);
    let request = Request::builder()
        .method(http::Method::PUT)
        .uri(format!("/bucket/object?partNumber=1&uploadId={upload}"))
        .body(body)
        .unwrap();
    let call = Call::begin(Box::leak(Box::new(AppState::new())), &request);
    (request, call)
}

#[tokio::test]
async fn multipart_requests_reach_the_next_handler_when_site_replication_is_disabled() {
    let (mut request, call) = upload_part(Body::from("part bytes"));
    request.extensions_mut().insert(SharedCall::new(call));
    let router = axum::Router::new()
        .fallback(|body: Bytes| async move { (StatusCode::ACCEPTED, body) })
        .layer(axum::middleware::from_fn(forward_uploads));

    let response = router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::ACCEPTED);
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes(), "part bytes");
}

#[tokio::test]
async fn a_client_disconnect_cannot_be_forwarded_as_a_partial_part() {
    let body = Body::from_stream(futures::stream::iter([
        Ok(Bytes::from_static(b"partial upload")),
        Err(std::io::Error::new(
            std::io::ErrorKind::ConnectionReset,
            "client disconnected",
        )),
    ]));
    let (request, call) = upload_part(body);
    let peer = ("https".into(), "peer.example".into());

    let response = forward(&call, request, &peer).await;

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(response.into_body().collect().await.unwrap().to_bytes().is_empty());
}

fn configure_sites(state: &'static AppState) {
    state.cells.rt.deployment_id_ptr.store(Some(Arc::new("here".into())));
    install_site_replication(state);
    let replication = site_replication_system(&state.repl);
    *replication.enabled.write() = true;
    for (id, endpoint) in [
        ("here", "https://local.example"),
        ("east", "https://east.example:9443"),
        ("west", "https://west.example"),
    ] {
        replication.state.write().peers.insert(
            id.into(),
            PeerInfo {
                deployment_id: id.into(),
                endpoint: endpoint.into(),
                ..Default::default()
            },
        );
    }
}

#[tokio::test]
async fn only_another_sites_upload_has_an_upstream() {
    let state = Box::leak(Box::new(AppState::new()));
    configure_sites(state);

    for (path, owner, expected) in [
        ("/bucket/object", Some("east"), Some(("https", "east.example:9443"))),
        ("/bucket/object", Some("west"), Some(("https", "west.example"))),
        ("/bucket/object", Some("here"), None),
        ("/bucket/object", Some("retired-site"), None),
        ("/bucket/object", None, None),
        ("/bucket", Some("east"), None),
        ("/", Some("east"), None),
    ] {
        let target = match owner {
            Some(owner) => {
                let upload = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .encode(format!("{owner}.abe1042c-d31a-43a7-91e2-656f6bd5ea2c"));
                format!("{path}?uploadId={upload}")
            }
            None => path.to_owned(),
        };
        let request = Request::builder().uri(target).body(Body::empty()).unwrap();
        let call = Call::begin(state, &request);

        assert_eq!(
            remote_site(&call).await,
            expected.map(|(scheme, authority)| (scheme.into(), authority.into())),
            "{path} {owner:?}"
        );
    }
}

#[tokio::test]
async fn a_joined_site_without_a_host_is_skipped_when_resolving_an_upload_owner() {
    let (_, call) = upload_part(Body::empty());
    configure_sites(call.state);
    // A received peer join stores the peers it was given. A URL can parse without an HTTP authority.
    site_replication_system(&call.state.repl).state.write().peers.get_mut("east").unwrap().endpoint =
        "file:///replica".to_owned();

    assert!(remote_site(&call).await.is_none());
}

#[tokio::test]
async fn an_unrecognized_upload_id_stays_on_the_local_path() {
    let (request, call) = upload_part(Body::empty());
    configure_sites(call.state);
    let mut request = request;
    *request.uri_mut() = "/bucket/object?partNumber=1&uploadId=legacy-id".parse().unwrap();
    let call = Call::begin(call.state, &request);

    assert_eq!(remote_site(&call).await, None);
}

#[tokio::test]
async fn a_remote_upload_cannot_be_served_locally_when_no_forwarder_is_installed() {
    let (mut request, call) = upload_part(Body::from("part bytes"));
    configure_sites(call.state);
    request.extensions_mut().insert(SharedCall::new(call));
    let router = axum::Router::new()
        .fallback(|| async { StatusCode::ACCEPTED })
        .layer(axum::middleware::from_fn(forward_uploads));

    let response = router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(response.into_body().collect().await.unwrap().to_bytes().is_empty());
}

struct UploadPeer {
    target: String,
}

#[async_trait::async_trait]
impl ForwardTransport for UploadPeer {
    async fn forward(&self, outgoing: http::Request<Body>) -> anyhow::Result<http::Response<Body>> {
        assert_eq!(outgoing.method(), http::Method::PUT);
        assert_eq!(outgoing.uri().to_string(), self.target);
        assert_eq!(outgoing.headers()["host"], "uploads.example");
        let labels: Vec<_> = outgoing.headers().get_all("x-amz-meta-label").iter().collect();
        assert_eq!(labels, ["first", "second"]);
        assert!(!outgoing.headers().contains_key("connection"));
        assert_eq!(outgoing.headers()["content-length"], "10");
        assert_eq!(axum::body::to_bytes(outgoing.into_body(), 64).await?, "part bytes");
        Ok(http::Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header("connection", "close")
            .header("x-amz-request-id", "at-peer")
            .body(Body::from("<Error><Code>AccessDenied</Code></Error>"))
            .unwrap())
    }
}

#[tokio::test]
async fn forwarding_keeps_the_signed_host_and_relays_the_peers_answer() {
    let (mut request, call) = upload_part(Body::from("part bytes"));
    configure_sites(call.state);
    let peer = UploadPeer {
        target: format!("https://east.example:9443{}", request.uri()),
    };
    let forwarder = Forwarder {
        pass_host: true,
        ..Default::default()
    }
    .with_transport(Arc::new(peer));
    *call.state.infra.forwarder.write() = Some(Arc::new(forwarder));
    request.headers_mut().insert("host", "uploads.example".parse().unwrap());
    request
        .headers_mut()
        .insert("connection", "keep-alive".parse().unwrap());
    request.headers_mut().insert("content-length", "10".parse().unwrap());
    request
        .headers_mut()
        .append("x-amz-meta-label", "first".parse().unwrap());
    request
        .headers_mut()
        .append("x-amz-meta-label", "second".parse().unwrap());
    request.extensions_mut().insert(SharedCall::new(call));
    let router = axum::Router::new()
        .fallback(|| async { StatusCode::ACCEPTED })
        .layer(axum::middleware::from_fn(forward_uploads));

    let response = router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(response.headers()["x-amz-request-id"], "at-peer");
    assert!(!response.headers().contains_key("connection"));
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "<Error><Code>AccessDenied</Code></Error>"
    );
}
