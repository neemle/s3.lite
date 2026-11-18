//! PORT OF go-src/internal/mcontext/ctxt.go (40 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

// Share a common context information between different
// packages in the upstream repository

use crate::internal::http as xhttp;

// ContextTraceType represents the type of golang Context key
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextTraceType(pub &'static str);

// ContextTraceKey is the key of TraceCtxt saved in a Golang context
pub const CONTEXT_TRACE_KEY: ContextTraceType = ContextTraceType("ctx-trace-info");

// TraceCtxt holds related tracing data of a http request.
//
// Go hands the *TraceCtxt around by pointer and the handler chain sets FuncName and the recorders' logging flags in
// place, so FuncName sits behind a lock here and the recorders are the shared (internally synchronized) halves.
#[derive(Default)]
pub struct TraceCtxt {
    pub request_recorder: Option<Arc<xhttp::RequestStats>>,
    pub response_recorder: Option<Arc<xhttp::ResponseStats>>,

    pub func_name: parking_lot::Mutex<String>,
    pub amz_req_id: String,
}

impl TraceCtxt {
    // tc.FuncName = name
    pub fn set_func_name(&self, name: impl Into<String>) {
        *self.func_name.lock() = name.into();
    }

    // tc.FuncName
    pub fn get_func_name(&self) -> String {
        self.func_name.lock().clone()
    }

    // tc.ResponseRecorder.LogErrBody = true
    pub fn set_log_err_body(&self) {
        if let Some(rr) = &self.response_recorder {
            rr.set_log_err_body(true);
        }
    }
}

impl Clone for TraceCtxt {
    fn clone(&self) -> Self {
        TraceCtxt {
            request_recorder: self.request_recorder.clone(),
            response_recorder: self.response_recorder.clone(),
            func_name: parking_lot::Mutex::new(self.get_func_name()),
            amz_req_id: self.amz_req_id.clone(),
        }
    }
}
