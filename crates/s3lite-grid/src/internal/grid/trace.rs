//! PORT OF go-src/internal/grid/trace.go (153 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::grid::trace;
use crate::internal::grid::connection::Connection;
use crate::internal::grid::grid::bytes_or_length;
use crate::internal::grid::handlers::{HANDLER_PREFIXES, is_remote_err};
use crate::internal::grid::msg::HandlerID;
use crate::internal::grid::muxclient::MuxClient;
use crate::internal::grid::types::{MSS, URLValues};
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;


use crate::internal::pubsub;
use crate::admin_types;
use s3lite_ctx::Ctx;

// A `TraceParam` stored in the request context carries the trace parameters of un-typed requests
// (`ctx.with_value(TraceParam::MSS(..))`); MSS and URL values are preferred.

impl Connection {
    // traceRequests adds request tracing to the connection.
    pub(crate) fn trace_requests(&mut self, publisher: Arc<pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>>) {
        self.trace = Some(Arc::new(Tracer {
            publisher: Some(publisher),
            trace_type: admin_types::TRACE_INTERNAL,
            prefix: "grid".to_string(),
            local: self.local.clone(),
            remote_host: self.remote_host.clone(),
            subroute: String::new(),
        }));
    }
}

impl Tracer {
    // subroute adds a specific subroute to the request.
    pub fn subroute(tracer: &Tracer, subroute: &str) -> Arc<Tracer> {
        let mut c2 = tracer.clone();
        c2.subroute = subroute.to_string();
        Arc::new(c2)
    }
}

#[derive(Clone)]
pub struct Tracer {
    pub publisher: Option<Arc<pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>>>,
    pub trace_type: admin_types::TraceType,
    pub prefix: String,
    pub local: String,
    pub remote_host: String,
    pub subroute: String,
}

pub(crate) const HTTP_SCHEME: &str = "http://";
pub(crate) const HTTPS_SCHEME: &str = "https://";

impl MuxClient {
    pub(crate) async fn trace_roundtrip(&self, ctx: &Ctx, tracer: Option<Arc<Tracer>>, handler_id: HandlerID, request: Vec<u8>) -> Result<Vec<u8>> {
        let tracer = match tracer {
            Some(tracer) if tracer.publisher.as_ref().map(|publisher| publisher.num_subscribers(tracer.trace_type)).unwrap_or(0) != 0 => tracer,
            _ => return self.roundtrip(handler_id, request).await,
        };

        let start = Timestamp::now();
        let start_i = std::time::Instant::now();
        let body = bytes_or_length(&request);
        let response = self.roundtrip(handler_id, request.clone()).await;
        let (end, dur) = (Timestamp::now(), start_i.elapsed());
        let call = TracedCall { handler: handler_id, start, end, dur, req_body: body, req_len: request.len(), resp: &response };
        let mut trace = tracer.trace_info(call);
        // If the context contains a TraceParam, add it to the trace path.
        // Should match SingleHandler.Call checks.
        trace.path = trace_param_path(std::mem::take(&mut trace.path), ctx.value::<TraceParam>());
        if let Some(http) = trace.http.as_mut() {
            http.req_info.path = trace.path.clone();
        }

        tracer.publisher.as_ref().unwrap().publish(trace);
        response
    }
}

// What a traced roundtrip did.
struct TracedCall<'a> {
    handler: HandlerID,
    start: Timestamp,
    end: Timestamp,
    dur: Duration,
    req_body: String,
    req_len: usize,
    resp: &'a Result<Vec<u8>>,
}

impl<'a> TracedCall<'a> {
    fn resp_bytes(&self) -> &'a [u8] {
        self.resp.as_deref().unwrap_or_default()
    }
}

impl Tracer {
    fn trace_info(&self, call: TracedCall) -> admin_types::TraceInfo {
        let (status, err_string) = match call.resp {
            Ok(_) => (200, String::new()), // http.StatusOK
            // http.StatusBadRequest for errors of the remote, http.StatusInternalServerError otherwise
            Err(err) => (if is_remote_err(err).is_none() { 500 } else { 400 }, err.to_string()),
        };
        let prefix = match HANDLER_PREFIXES.get(call.handler.0 as usize) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => self.prefix.clone(),
        };
        admin_types::TraceInfo {
            trace_type: self.trace_type,
            func_name: prefix + "." + &call.handler.string(),
            node_name: trim_scheme(&self.remote_host),
            time: call.start,
            duration: call.dur,
            path: self.subroute.clone(),
            error: err_string,
            bytes: (call.req_len + call.resp_bytes().len()) as i64,
            http: Some(self.http_stats(call, status)),
            ..Default::default()
        }
    }

    fn http_stats(&self, call: TracedCall, status: i32) -> admin_types::TraceHTTPStats {
        let respb = call.resp_bytes();
        admin_types::TraceHTTPStats {
            req_info: admin_types::TraceRequestInfo {
                time: call.start,
                proto: "grid".to_string(),
                method: "REQ".to_string(),
                client: trim_scheme(&self.local),
                headers: Default::default(),
                path: self.subroute.clone(),
                body: call.req_body.into_bytes(),
                ..Default::default()
            },
            resp_info: admin_types::TraceResponseInfo {
                time: call.end,
                headers: Default::default(),
                status_code: status,
                body: bytes_or_length(respb).into_bytes(),
                ..Default::default()
            },
            call_stats: admin_types::TraceCallStats {
                input_bytes: call.req_len as isize,
                output_bytes: respb.len() as isize,
                time_to_first_byte: call.dur,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

// Following trimming is needed for consistency between outputs with other internode traces.
fn trim_scheme(host: &str) -> String {
    host.trim_start_matches(HTTPS_SCHEME).trim_start_matches(HTTP_SCHEME).to_string()
}

// The trace path of the request, with the parameters the context carries.
// TODO(port): Go type switch over `any`; modelled with TraceParam enum.
fn trace_param_path(path: String, param: Option<TraceParam>) -> String {
    match param {
        Some(TraceParam::MSS(typed)) => path + &typed.to_query(),
        Some(TraceParam::URLValues(typed)) => path + &typed.get_all_values().encode_value(),
        Some(TraceParam::String(typed)) => format!("{}?{}", path, typed),
        None => path,
    }
}

// Helper for the value stored as TraceParam in the context.
#[derive(Clone)]
pub(crate) enum TraceParam {
    MSS(MSS),
    URLValues(URLValues),
    String(String),
}
