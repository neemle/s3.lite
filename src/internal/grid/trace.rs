//! PORT OF go-src/internal/grid/trace.go (153 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use tokio_util::sync::CancellationToken;

use crate::internal::pubsub;
use crate::madmin;
use crate::vendor::context::Context;

// TraceParamsKey allows to pass trace parameters to the request via context.
// This is only needed when un-typed requests are used.
// MSS, map[string]string types are preferred, but any struct with exported fields will work.
#[derive(Clone, Copy, Default, Debug)]
pub struct TraceParamsKey {}

impl Connection {
    // traceRequests adds request tracing to the connection.
    pub fn traceRequests(&mut self, p: Arc<pubsub::PubSub<madmin::TraceInfo, madmin::TraceType>>) {
        self.trace = Some(Arc::new(tracer {
            Publisher: Some(p),
            TraceType: madmin::TraceInternal,
            Prefix: "grid".to_string(),
            Local: self.Local.clone(),
            Remote: self.Remote.clone(),
            Subroute: "".to_string(),
        }));
    }
}

impl tracer {
    // subroute adds a specific subroute to the request.
    pub fn subroute(c: Option<&tracer>, subroute: &str) -> Option<Arc<tracer>> {
        let c = match c {
            None => return None,
            Some(c) => c,
        };
        let mut c2 = c.clone();
        c2.Subroute = subroute.to_string();
        Some(Arc::new(c2))
    }
}

#[derive(Clone)]
pub struct tracer {
    pub Publisher: Option<Arc<pubsub::PubSub<madmin::TraceInfo, madmin::TraceType>>>,
    pub TraceType: madmin::TraceType,
    pub Prefix: String,
    pub Local: String,
    pub Remote: String,
    pub Subroute: String,
}

pub const httpScheme: &str = "http://";
pub const httpsScheme: &str = "https://";

impl muxClient {
    pub async fn traceRoundtrip(&self, ctx: &Context, t: Option<Arc<tracer>>, h: HandlerID, req: Vec<u8>) -> Result<Vec<u8>> {
        let t = match t {
            Some(t) if t.Publisher.as_ref().map(|p| p.NumSubscribers(t.TraceType)).unwrap_or(0) != 0 => t,
            _ => return self.roundtrip(h, req).await,
        };

        // Following trimming is needed for consistency between outputs with other internode traces.
        let local = t.Local.trim_start_matches(httpsScheme);
        let local = local.trim_start_matches(httpScheme).to_string();
        let remote = t.Remote.trim_start_matches(httpsScheme);
        let remote = remote.trim_start_matches(httpScheme).to_string();

        let start = crate::domain::kernel::gotime::Now();
        let start_i = std::time::Instant::now();
        let body = bytesOrLength(&req);
        let resp = self.roundtrip(h, req.clone()).await;
        let end = crate::domain::kernel::gotime::Now();
        let dur = start_i.elapsed();
        let mut status = 200; // http.StatusOK
        let mut errString = String::new();
        if let Err(err) = &resp {
            errString = err.to_string();
            if IsRemoteErr(err).is_none() {
                status = 500; // http.StatusInternalServerError
            } else {
                status = 400; // http.StatusBadRequest
            }
        }
        let respb: Vec<u8> = match &resp {
            Ok(r) => r.clone(),
            Err(_) => Vec::new(),
        };

        let mut prefix = t.Prefix.clone();
        if let Some(p) = handlerPrefixes.get(h.0 as usize) {
            if !p.is_empty() {
                prefix = p.to_string();
            }
        }
        let mut trace = madmin::TraceInfo {
            TraceType: t.TraceType,
            FuncName: prefix + "." + &h.String(),
            NodeName: remote,
            Time: start,
            Duration: dur,
            Path: t.Subroute.clone(),
            Error: errString,
            Bytes: (req.len() + respb.len()) as i64,
            HTTP: Some(madmin::TraceHTTPStats {
                ReqInfo: madmin::TraceRequestInfo {
                    Time: start,
                    Proto: "grid".to_string(),
                    Method: "REQ".to_string(),
                    Client: local,
                    Headers: Default::default(),
                    Path: t.Subroute.clone(),
                    Body: body.into_bytes(),
                    ..Default::default()
                },
                RespInfo: madmin::TraceResponseInfo {
                    Time: end,
                    Headers: Default::default(),
                    StatusCode: status,
                    Body: bytesOrLength(&respb).into_bytes(),
                    ..Default::default()
                },
                CallStats: madmin::TraceCallStats {
                    InputBytes: req.len() as isize,
                    OutputBytes: respb.len() as isize,
                    TimeToFirstByte: dur,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        };
        // If the context contains a TraceParamsKey, add it to the trace path.
        let v = ctx.Value::<TraceParam>(&TraceParamsKey {});
        // Should match SingleHandler.Call checks.
        // TODO(port): Go type switch over `any`; modelled with TraceParam enum.
        match v {
            Some(TraceParam::MSS(typed)) => {
                trace.Path += &typed.ToQuery();
            }
            Some(TraceParam::MapStringString(typed)) => {
                let m = MSS(Some(typed));
                trace.Path += &m.ToQuery();
            }
            Some(TraceParam::URLValues(typed)) => {
                trace.Path += &typed.Values().Encode();
            }
            Some(TraceParam::NoPayload) => {
                trace.Path = format!("{}?payload={}", trace.Path, "*grid.NoPayload");
            }
            Some(TraceParam::Bytes) => {
                trace.Path = format!("{}?payload={}", trace.Path, "*grid.Bytes");
            }
            Some(TraceParam::String(typed)) => {
                trace.Path = format!("{}?{}", trace.Path, typed);
            }
            _ => {}
        }
        if let Some(h) = trace.HTTP.as_mut() {
            h.ReqInfo.Path = trace.Path.clone();
        }

        t.Publisher.as_ref().unwrap().Publish(trace);
        resp
    }
}

// TODO(port): helper for the Go `any` stored under TraceParamsKey in context.
#[derive(Clone)]
pub enum TraceParam {
    MSS(MSS),
    MapStringString(HashMap<String, String>),
    URLValues(URLValues),
    NoPayload,
    Bytes,
    String(String),
}
