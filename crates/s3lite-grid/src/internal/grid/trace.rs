//! PORT OF go-src/internal/grid/trace.go (153 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use tokio_util::sync::CancellationToken;

use crate::internal::pubsub;
use crate::admin_types;
use s3lite_ctx::Ctx;

// A `TraceParam` stored in the request context carries the trace parameters of un-typed requests
// (`ctx.with_value(TraceParam::MSS(..))`); MSS and URL values are preferred.

impl Connection {
    // traceRequests adds request tracing to the connection.
    pub fn traceRequests(&mut self, p: Arc<pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>>) {
        self.trace = Some(Arc::new(tracer {
            Publisher: Some(p),
            TraceType: admin_types::TraceInternal,
            Prefix: "grid".to_string(),
            Local: self.Local.clone(),
            Remote: self.Remote.clone(),
            Subroute: String::new(),
        }));
    }
}

impl tracer {
    // subroute adds a specific subroute to the request.
    pub fn subroute(c: Option<&tracer>, subroute: &str) -> Option<Arc<tracer>> {
        let c = c?;
        let mut c2 = c.clone();
        c2.Subroute = subroute.to_string();
        Some(Arc::new(c2))
    }
}

#[derive(Clone)]
pub struct tracer {
    pub Publisher: Option<Arc<pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>>>,
    pub TraceType: admin_types::TraceType,
    pub Prefix: String,
    pub Local: String,
    pub Remote: String,
    pub Subroute: String,
}

pub const httpScheme: &str = "http://";
pub const httpsScheme: &str = "https://";

impl muxClient {
    pub async fn traceRoundtrip(&self, ctx: &Ctx, t: Option<Arc<tracer>>, h: HandlerID, req: Vec<u8>) -> Result<Vec<u8>> {
        let t = match t {
            Some(t) if t.Publisher.as_ref().map(|p| p.NumSubscribers(t.TraceType)).unwrap_or(0) != 0 => t,
            _ => return self.roundtrip(h, req).await,
        };

        let start = Timestamp::now();
        let start_i = std::time::Instant::now();
        let body = bytesOrLength(&req);
        let resp = self.roundtrip(h, req.clone()).await;
        let (end, dur) = (Timestamp::now(), start_i.elapsed());
        let call = TracedCall { handler: h, start, end, dur, reqBody: body, reqLen: req.len(), resp: &resp };
        let mut trace = t.traceInfo(call);
        // If the context contains a TraceParam, add it to the trace path.
        // Should match SingleHandler.Call checks.
        trace.Path = traceParamPath(std::mem::take(&mut trace.Path), ctx.value::<TraceParam>());
        if let Some(h) = trace.HTTP.as_mut() {
            h.ReqInfo.Path = trace.Path.clone();
        }

        t.Publisher.as_ref().unwrap().Publish(trace);
        resp
    }
}

// What a traced roundtrip did.
struct TracedCall<'a> {
    handler: HandlerID,
    start: Timestamp,
    end: Timestamp,
    dur: Duration,
    reqBody: String,
    reqLen: usize,
    resp: &'a Result<Vec<u8>>,
}

impl<'a> TracedCall<'a> {
    fn respBytes(&self) -> &'a [u8] {
        self.resp.as_deref().unwrap_or_default()
    }
}

impl tracer {
    fn traceInfo(&self, c: TracedCall) -> admin_types::TraceInfo {
        let (status, errString) = match c.resp {
            Ok(_) => (200, String::new()), // http.StatusOK
            // http.StatusBadRequest for errors of the remote, http.StatusInternalServerError otherwise
            Err(err) => (if IsRemoteErr(err).is_none() { 500 } else { 400 }, err.to_string()),
        };
        let prefix = match handlerPrefixes.get(c.handler.0 as usize) {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => self.Prefix.clone(),
        };
        admin_types::TraceInfo {
            TraceType: self.TraceType,
            FuncName: prefix + "." + &c.handler.String(),
            NodeName: trimScheme(&self.Remote),
            Time: c.start,
            Duration: c.dur,
            Path: self.Subroute.clone(),
            Error: errString,
            Bytes: (c.reqLen + c.respBytes().len()) as i64,
            HTTP: Some(self.httpStats(c, status)),
            ..Default::default()
        }
    }

    fn httpStats(&self, c: TracedCall, status: i32) -> admin_types::TraceHTTPStats {
        let respb = c.respBytes();
        admin_types::TraceHTTPStats {
            ReqInfo: admin_types::TraceRequestInfo {
                Time: c.start,
                Proto: "grid".to_string(),
                Method: "REQ".to_string(),
                Client: trimScheme(&self.Local),
                Headers: Default::default(),
                Path: self.Subroute.clone(),
                Body: c.reqBody.into_bytes(),
                ..Default::default()
            },
            RespInfo: admin_types::TraceResponseInfo {
                Time: c.end,
                Headers: Default::default(),
                StatusCode: status,
                Body: bytesOrLength(respb).into_bytes(),
                ..Default::default()
            },
            CallStats: admin_types::TraceCallStats {
                InputBytes: c.reqLen as isize,
                OutputBytes: respb.len() as isize,
                TimeToFirstByte: c.dur,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

// Following trimming is needed for consistency between outputs with other internode traces.
fn trimScheme(host: &str) -> String {
    host.trim_start_matches(httpsScheme).trim_start_matches(httpScheme).to_string()
}

// The trace path of the request, with the parameters the context carries.
// TODO(port): Go type switch over `any`; modelled with TraceParam enum.
fn traceParamPath(path: String, v: Option<TraceParam>) -> String {
    match v {
        Some(TraceParam::MSS(typed)) => path + &typed.ToQuery(),
        Some(TraceParam::MapStringString(typed)) => path + &MSS(Some(typed)).ToQuery(),
        Some(TraceParam::URLValues(typed)) => path + &typed.Values().Encode(),
        Some(TraceParam::NoPayload) => format!("{}?payload={}", path, "*grid.NoPayload"),
        Some(TraceParam::Bytes) => format!("{}?payload={}", path, "*grid.Bytes"),
        Some(TraceParam::String(typed)) => format!("{}?{}", path, typed),
        None => path,
    }
}

// Helper for the value stored as TraceParam in the context.
#[derive(Clone)]
pub enum TraceParam {
    MSS(MSS),
    MapStringString(HashMap<String, String>),
    URLValues(URLValues),
    NoPayload,
    Bytes,
    String(String),
}
