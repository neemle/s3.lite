use super::*;
use crate::doubles_tests::headers;
use http::{Method, Uri};
use s3lite_services::cmd::AppState;

#[test]
fn a_presigned_payload_hash_takes_precedence_over_the_header() {
    const QUERY_HASH: &str = "3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7";
    let state = AppState::new();
    let uri: Uri = format!("/records/archive?X-Amz-Credential=u%2F20261130%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Content-Sha256={QUERY_HASH}").parse().unwrap();
    let head = ReqHead::new(
        &Method::PUT, &uri, &headers(&[("x-amz-content-sha256", EMPTY_SHA256)]), "", false,
    );

    assert_eq!(payload_sha256(state.host_ports(), &head), QUERY_HASH);
}

#[test]
fn an_empty_body_hash_on_a_nonempty_payload_is_only_tolerated_outside_strict_mode() {
    let state = AppState::new();
    let uri = Uri::from_static("/records/archive");
    let head = ReqHead::new(
        &Method::PUT, &uri,
        &headers(&[("content-length", "4"), ("x-amz-content-sha256", EMPTY_SHA256)]), "", false,
    );
    state.cells.rt.server_ctxt.write().strict_s3_compat = false;
    assert_eq!(payload_sha256(state.host_ports(), &head), "");

    state.cells.rt.server_ctxt.write().strict_s3_compat = true;
    assert_eq!(payload_sha256(state.host_ports(), &head), EMPTY_SHA256);
}
