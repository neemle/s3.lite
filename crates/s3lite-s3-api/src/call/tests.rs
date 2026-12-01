use super::*;
use axum::body::Body;
use s3lite_http::internal::http::ConnMeta;

fn begin(connection: Option<ConnMeta>) -> Call {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let mut req = axum::extract::Request::builder().uri("/photos/cat.png").header("host", "localhost").body(Body::empty()).unwrap();
    if let Some(connection) = connection {
        req.extensions_mut().insert(connection);
    }
    Call::begin(state, &req)
}

/// `aws:SecureTransport` of a bucket policy reads the connection: true on TLS, false on plain HTTP and for a request
/// that carries no connection facts.
#[test]
fn the_tls_state_of_the_connection_is_the_secure_transport_value() {
    let mut tls = ConnMeta::detached();
    tls.tls = Some(Default::default());
    let call = begin(Some(tls));
    assert!(call.head.secure);
    let plain = begin(Some(ConnMeta::detached()));
    assert!(!plain.head.secure);
    assert!(!begin(None).head.secure);
}

#[test]
fn the_peer_address_of_the_connection_reaches_the_request() {
    let mut connection = ConnMeta::detached();
    connection.remote = "10.1.2.3:5000".to_string();
    assert_eq!(begin(Some(connection)).head.remote_addr, "10.1.2.3:5000");
}

#[test]
fn tracing_can_record_the_path_when_an_invalid_port_prevents_virtual_host_parsing() {
    let state = Box::leak(Box::new(AppState::new()));
    state.cells.rt.domain_names.write().push("s3.example".into());
    let request = http::Request::get("/photos/cat.png")
        .header("host", "photos.s3.example:wrong-port")
        .body(Body::empty())
        .unwrap();

    let call = Call::begin(state, &request);

    assert_eq!(call.target(), ("photos".into(), "cat.png".into()));
}

#[test]
fn a_request_that_did_not_pass_the_envelope_is_a_service_that_is_not_installed() {
    let mut extensions = http::Extensions::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Call::of(&extensions)));
    let payload = outcome.err().expect("no call in the extensions");
    let missing = s3lite_services::cmd::NotInitialized::from_payload(payload.as_ref()).expect("the panic names the service");
    assert!(missing.service.ends_with("Call"), "{missing}");

    extensions.insert(std::sync::Arc::new(begin(None)));
    assert_eq!(Call::of(&extensions).head.url.path, "/photos/cat.png");
}
