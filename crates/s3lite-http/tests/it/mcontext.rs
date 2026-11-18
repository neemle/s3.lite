//! `mcontext::TraceCtxt`: the per-request trace data shared between the handler chain and the audit/trace code.
use s3lite_http::internal::http as xhttp;
use s3lite_http::internal::mcontext::{CONTEXT_TRACE_KEY, TraceCtxt};
use std::sync::Arc;

#[test]
fn the_context_key_is_stable() {
    assert_eq!(CONTEXT_TRACE_KEY.0, "ctx-trace-info");
}

#[test]
fn func_name_is_set_in_place_through_a_shared_reference() {
    let tc = Arc::new(TraceCtxt::default());
    assert_eq!(tc.get_func_name(), "");
    let other = tc.clone();
    other.set_func_name("s3.PutObject");
    assert_eq!(tc.get_func_name(), "s3.PutObject");
}

#[test]
fn a_clone_owns_its_func_name_but_keeps_the_request_id() {
    let tc = TraceCtxt { amz_req_id: "REQ1".into(), ..Default::default() };
    tc.set_func_name("a");
    let copy = tc.clone();
    copy.set_func_name("b");
    assert_eq!(tc.get_func_name(), "a");
    assert_eq!(copy.get_func_name(), "b");
    assert_eq!(copy.amz_req_id, "REQ1");
}

#[test]
fn set_log_err_body_without_a_response_recorder_is_a_no_op() {
    TraceCtxt::default().set_log_err_body();
}

#[test]
fn set_log_err_body_switches_the_recorder_that_the_trace_shares() {
    let stats = Arc::new(xhttp::ResponseStats::new());
    let tc = TraceCtxt { response_recorder: Some(stats.clone()), ..Default::default() };
    tc.set_log_err_body();
    stats.note_header(500, []);
    stats.note_write(b"bad", 3);
    assert_eq!(stats.body(&http::HeaderMap::new()), b"bad".to_vec(), "an error body is kept once the trace asked for it");
}
