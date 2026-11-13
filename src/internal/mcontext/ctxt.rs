//! PORT OF go-src/internal/mcontext/ctxt.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// Share a common context information between different
// packages in github.com/minio/minio

use crate::internal::http as xhttp;

// ContextTraceType represents the type of golang Context key
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContextTraceType(pub &'static str);

// ContextTraceKey is the key of TraceCtxt saved in a Golang context
pub const ContextTraceKey: ContextTraceType = ContextTraceType("ctx-trace-info");

// TraceCtxt holds related tracing data of a http request.
#[derive(Default, Clone)]
pub struct TraceCtxt {
    pub RequestRecorder: Option<Arc<xhttp::RequestRecorder>>,
    pub ResponseRecorder: Option<Arc<xhttp::ResponseRecorder>>,

    pub FuncName: String,
    pub AmzReqID: String,
}
