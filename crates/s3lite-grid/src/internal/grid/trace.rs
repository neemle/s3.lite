//! PORT OF go-src/internal/grid/trace.go (153 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;


use crate::internal::pubsub;
use crate::admin_types;
use s3lite_ctx::Ctx;

// A `TraceParam` stored in the request context carries the trace parameters of un-typed requests
// (`ctx.with_value(TraceParam::MSS(..))`); MSS and URL values are preferred.

impl Connection {
    // traceRequests adds request tracing to the connection.
    pub(crate) fn trace_requests(&mut self, p: Arc<pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>>) {
        self.trace = Some(Arc::new(Tracer {
            publisher: Some(p),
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
    pub fn subroute(c: Option<&Tracer>, subroute: &str) -> Option<Arc<Tracer>> {
        let c = c?;
        let mut c2 = c.clone();
        c2.subroute = subroute.to_string();
        Some(Arc::new(c2))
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

pub const HTTP_SCHEME: &str = "http://";
pub const HTTPS_SCHEME: &str = "https://";

impl MuxClient {
    pub(crate) async fn trace_roundtrip(&self, ctx: &Ctx, t: Option<Arc<Tracer>>, h: HandlerID, request: Vec<u8>) -> Result<Vec<u8>> {
        let t = match t {
            Some(t) if t.publisher.as_ref().map(|p| p.num_subscribers(t.trace_type)).unwrap_or(0) != 0 => t,
            _ => return self.roundtrip(h, request).await,
        };

        let start = Timestamp::now();
        let start_i = std::time::Instant::now();
        let body = bytes_or_length(&request);
        let response = self.roundtrip(h, request.clone()).await;
        let (end, dur) = (Timestamp::now(), start_i.elapsed());
        let call = TracedCall { handler: h, start, end, dur, req_body: body, req_len: request.len(), resp: &response };
        let mut trace = t.trace_info(call);
        // If the context contains a TraceParam, add it to the trace path.
        // Should match SingleHandler.Call checks.
        trace.path = trace_param_path(std::mem::take(&mut trace.path), ctx.value::<TraceParam>());
        if let Some(h) = trace.http.as_mut() {
            h.req_info.path = trace.path.clone();
        }

        t.publisher.as_ref().unwrap().publish(trace);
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
    fn trace_info(&self, c: TracedCall) -> admin_types::TraceInfo {
        let (status, err_string) = match c.resp {
            Ok(_) => (200, String::new()), // http.StatusOK
            // http.StatusBadRequest for errors of the remote, http.StatusInternalServerError otherwise
            Err(err) => (if is_remote_err(err).is_none() { 500 } else { 400 }, err.to_string()),
        };
        let prefix = match HANDLER_PREFIXES.get(c.handler.0 as usize) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => self.prefix.clone(),
        };
        admin_types::TraceInfo {
            trace_type: self.trace_type,
            func_name: prefix + "." + &c.handler.string(),
            node_name: trim_scheme(&self.remote_host),
            time: c.start,
            duration: c.dur,
            path: self.subroute.clone(),
            error: err_string,
            bytes: (c.req_len + c.resp_bytes().len()) as i64,
            http: Some(self.http_stats(c, status)),
            ..Default::default()
        }
    }

    fn http_stats(&self, c: TracedCall, status: i32) -> admin_types::TraceHTTPStats {
        let respb = c.resp_bytes();
        admin_types::TraceHTTPStats {
            req_info: admin_types::TraceRequestInfo {
                time: c.start,
                proto: "grid".to_string(),
                method: "REQ".to_string(),
                client: trim_scheme(&self.local),
                headers: Default::default(),
                path: self.subroute.clone(),
                body: c.req_body.into_bytes(),
                ..Default::default()
            },
            resp_info: admin_types::TraceResponseInfo {
                time: c.end,
                headers: Default::default(),
                status_code: status,
                body: bytes_or_length(respb).into_bytes(),
                ..Default::default()
            },
            call_stats: admin_types::TraceCallStats {
                input_bytes: c.req_len as isize,
                output_bytes: respb.len() as isize,
                time_to_first_byte: c.dur,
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
fn trace_param_path(path: String, v: Option<TraceParam>) -> String {
    match v {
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
