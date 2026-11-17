//! `mcontext::TraceCtxt`: the per-request trace data shared between the handler chain and the audit/trace code.
use s3lite_http::internal::http as xhttp;
use s3lite_http::internal::mcontext::{ContextTraceKey, TraceCtxt};
use std::sync::Arc;

#[test]
fn the_context_key_is_stable() {
    assert_eq!(ContextTraceKey.0, "ctx-trace-info");
}

#[test]
fn func_name_is_set_in_place_through_a_shared_reference() {
    let tc = Arc::new(TraceCtxt::default());
    assert_eq!(tc.GetFuncName(), "");
    let other = tc.clone();
    other.SetFuncName("s3.PutObject");
    assert_eq!(tc.GetFuncName(), "s3.PutObject");
}

#[test]
fn a_clone_owns_its_func_name_but_keeps_the_request_id() {
    let tc = TraceCtxt { AmzReqID: "REQ1".into(), ..Default::default() };
    tc.SetFuncName("a");
    let copy = tc.clone();
    copy.SetFuncName("b");
    assert_eq!(tc.GetFuncName(), "a");
    assert_eq!(copy.GetFuncName(), "b");
    assert_eq!(copy.AmzReqID, "REQ1");
}

#[test]
fn set_log_err_body_without_a_response_recorder_is_a_no_op() {
    TraceCtxt::default().SetLogErrBody();
}

#[test]
fn set_log_err_body_switches_the_recorder_that_the_trace_shares() {
    let stats = Arc::new(xhttp::ResponseStats::new());
    let tc = TraceCtxt { ResponseRecorder: Some(stats.clone()), ..Default::default() };
    tc.SetLogErrBody();
    stats.note_header(500, []);
    stats.note_write(b"bad", 3);
    assert_eq!(stats.Body(&http::HeaderMap::new()), b"bad".to_vec(), "an error body is kept once the trace asked for it");
}
