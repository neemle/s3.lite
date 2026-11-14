//! PORT OF go-src/internal/mcontext/ctxt.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Share a common context information between different
// packages in the upstream repository

use crate::internal::http as xhttp;

// ContextTraceType represents the type of golang Context key
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextTraceType(pub &'static str);

// ContextTraceKey is the key of TraceCtxt saved in a Golang context
pub const ContextTraceKey: ContextTraceType = ContextTraceType("ctx-trace-info");

// TraceCtxt holds related tracing data of a http request.
//
// Go hands the *TraceCtxt around by pointer and the handler chain sets FuncName and the recorders' logging flags in
// place, so FuncName sits behind a lock here and the recorders are the shared (internally synchronized) halves.
#[derive(Default)]
pub struct TraceCtxt {
    pub RequestRecorder: Option<Arc<xhttp::RequestStats>>,
    pub ResponseRecorder: Option<Arc<xhttp::ResponseStats>>,

    pub FuncName: parking_lot::Mutex<String>,
    pub AmzReqID: String,
}

impl TraceCtxt {
    // tc.FuncName = name
    pub fn SetFuncName(&self, name: impl Into<String>) {
        *self.FuncName.lock() = name.into();
    }

    // tc.FuncName
    pub fn GetFuncName(&self) -> String {
        self.FuncName.lock().clone()
    }

    // tc.ResponseRecorder.LogErrBody = true
    pub fn SetLogErrBody(&self) {
        if let Some(rr) = &self.ResponseRecorder {
            rr.SetLogErrBody(true);
        }
    }
}

impl Clone for TraceCtxt {
    fn clone(&self) -> Self {
        TraceCtxt {
            RequestRecorder: self.RequestRecorder.clone(),
            ResponseRecorder: self.ResponseRecorder.clone(),
            FuncName: parking_lot::Mutex::new(self.GetFuncName()),
            AmzReqID: self.AmzReqID.clone(),
        }
    }
}
