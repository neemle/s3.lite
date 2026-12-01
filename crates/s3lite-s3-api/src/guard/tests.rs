use super::*;
use axum::body::Body;
use s3lite_http::internal::http::ConnMeta;
use s3lite_services::cmd::AppState;
use std::sync::atomic::Ordering;

#[test]
fn tls_accepts_the_encryption_headers_used_to_copy_an_sse_c_object() {
    let state = Box::leak(Box::new(AppState::new()));
    state.cells.rt.is_tls.store(true, Ordering::SeqCst);
    let mut request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256")
        .body(Body::empty())
        .unwrap();
    let mut connection = ConnMeta::detached();
    connection.tls = Some(Default::default());
    request.extensions_mut().insert(connection);
    let call = Call::begin(state, &request);

    assert!(insecure_ssec(&call).is_ok());
}
