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
