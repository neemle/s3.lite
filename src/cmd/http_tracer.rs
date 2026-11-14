//! PORT OF go-src/cmd/http-tracer.go (200 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::vendor::context;
use crate::vendor::net_http as http;
use crate::vendor::runtime;
use crate::madmin;
use crate::internal::handlers;
use crate::internal::http as xhttp;
use crate::internal::mcontext;

pub static ldapPwdRegex: Lazy<regex::Regex> = Lazy::new(|| regex::Regex::new("(?s)(^.*?)LDAPPassword=([^&]*?)(&(.*?))?$").unwrap());

// redact LDAP password if part of string
pub fn redactLDAPPwd(s: &str) -> String {
    if let Some(caps) = ldapPwdRegex.captures(s) {
        // Go's FindStringSubmatch returns "" for unmatched optional groups; len(parts) > 3 always holds on match.
        let parts: Vec<&str> = (0..caps.len()).map(|i| caps.get(i).map(|m| m.as_str()).unwrap_or("")).collect();
        if parts.len() > 3 {
            return parts[1].to_string() + "LDAPPassword=*REDACTED*" + parts[3];
        }
    }
    return s.to_string();
}

// getOpName sanitizes the operation name for mc
pub fn getOpName(name: &str) -> String {
    let mut op = name.strip_prefix("github.com/minio/minio/cmd.").unwrap_or(name).to_string();
    op = op.strip_suffix("Handler-fm").unwrap_or(&op).to_string();
    op = op.replacen("objectAPIHandlers", "s3", 1);
    op = op.replacen("adminAPIHandlers", "admin", 1);
    op = op.replacen("(*storageRESTServer)", "storageR", 1);
    op = op.replacen("(*peerRESTServer)", "peer", 1);
    op = op.replacen("(*lockRESTServer)", "lockR", 1);
    op = op.replacen("(*stsAPIHandlers)", "sts", 1);
    op = op.replacen("(*peerS3Server)", "s3", 1);
    op = op.replacen("ClusterCheckHandler", "health.Cluster", 1);
    op = op.replacen("ClusterReadCheckHandler", "health.ClusterRead", 1);
    op = op.replacen("LivenessCheckHandler", "health.Liveness", 1);
    op = op.replacen("ReadinessCheckHandler", "health.Readiness", 1);
    op = op.replacen("-fm", "", 1);
    return op;
}

// getTraceCtxt - ctx.Value(mcontext.ContextTraceKey).(*mcontext.TraceCtxt)
pub fn getTraceCtxt(ctx: &context::Context) -> Option<Arc<mcontext::TraceCtxt>> {
    ctx.Value::<Arc<mcontext::TraceCtxt>>(&mcontext::ContextTraceKey)
}

// If trace is enabled, execute the request if it is traced by other handlers
// otherwise, generate a trace event with request information but no response.
pub fn httpTracerMiddleware(h: http::Handler) -> http::Handler {
    return http::HandlerFunc::new(move |w: http::ResponseWriterHandle, mut r: http::Request| {
        let h = h.clone();
        async move {
            // Setup a http request response recorder - this is needed for
            // http stats requests and audit if enabled.
            // The recorders are split in the writer / reader half that sits in the request chain and the shared
            // stats half that the trace context keeps (Go shares one *ResponseRecorder / *RequestRecorder).
            let respRecorder = xhttp::NewResponseRecorder(Box::new(w.clone()));
            let respStats = respRecorder.Stats();

            // Setup a http request body recorder
            let reqRecorder = xhttp::NewRequestRecorder(Box::new(r.Body.clone()));
            let reqStats = reqRecorder.Stats();
            r.Body = http::Body::from_reader(reqRecorder);

            // Create tracing data structure and associate it to the request context
            let tc = mcontext::TraceCtxt {
                AmzReqID: w.Header().Get(xhttp::AmzRequestID),
                RequestRecorder: Some(reqStats.clone()),
                ResponseRecorder: Some(respStats.clone()),
                ..Default::default()
            };
            let tc = Arc::new(tc);

            r = r.WithContext(context::WithValue(r.Context(), mcontext::ContextTraceKey, tc.clone()));

            let reqStartTime = crate::domain::kernel::gotime::Now();
            let mut sw = respRecorder;
            h.ServeHTTP(&mut sw, r.clone()).await;
            let reqEndTime = crate::domain::kernel::gotime::Now();

            if globalTrace.NumSubscribers(madmin::TraceS3 | madmin::TraceInternal) == 0 {
                // no subscribers nothing to trace.
                return;
            }

            let mut tt = madmin::TraceInternal;
            if tc.GetFuncName().starts_with("s3.") {
                tt = madmin::TraceS3;
            }

            // Calculate input body size with headers
            let mut reqHeaders = r.Header.Clone();
            reqHeaders.Set("Host", &r.Host);
            if r.TransferEncoding.len() == 0 {
                reqHeaders.Set("Content-Length", &(r.ContentLength as isize).to_string());
            } else {
                reqHeaders.Set("Transfer-Encoding", &r.TransferEncoding.join(","));
            }
            let mut inputBytes = reqStats.Size() as isize;
            for (k, v) in reqHeaders.iter() {
                inputBytes += (k.len() + v.len()) as isize; // NOTE: Go adds len(v) of the []string slice (element count)
            }

            // Calculate node name
            let mut nodeName = r.Host.clone();
            if globalIsDistErasure.load(std::sync::atomic::Ordering::SeqCst) {
                nodeName = globalLocalNodeName.read().clone();
            }
            // net.SplitHostPort(nodeName)
            if let Some((host, port)) = nodeName.clone().rsplit_once(':') {
                if !host.contains(':') || (host.starts_with('[') && host.ends_with(']')) {
                    if port == "443" || port == "80" {
                        nodeName = host.trim_start_matches('[').trim_end_matches(']').to_string();
                    }
                }
            }

            // Calculate reqPath
            let mut reqPath = r.URL.RawPath.clone();
            if reqPath == "" {
                reqPath = r.URL.Path.clone();
            }

            // Calculate function name
            let mut funcName = tc.GetFuncName();
            if funcName == "" {
                funcName = "<unknown>".to_string();
            }

            // The header of the response as written (the recorder wraps this very writer).
            let respHeaders = w.Header().Clone();

            let t = madmin::TraceInfo {
                TraceType: tt,
                FuncName: funcName,
                NodeName: nodeName,
                Time: reqStartTime,
                Duration: (reqEndTime - respStats.StartTime).to_std().unwrap_or_default(),
                Path: reqPath.clone(),
                Bytes: (inputBytes + respStats.Size() as isize) as i64,
                HTTP: Some(madmin::TraceHTTPStats {
                    ReqInfo: madmin::TraceRequestInfo {
                        Time: reqStartTime,
                        Proto: r.Proto.clone(),
                        Method: r.Method.clone(),
                        RawQuery: redactLDAPPwd(&r.URL.RawQuery),
                        Client: handlers::GetSourceIP(&r),
                        Headers: reqHeaders,
                        Path: reqPath,
                        Body: reqStats.Data(),
                    },
                    RespInfo: madmin::TraceResponseInfo {
                        Time: reqEndTime,
                        Headers: respHeaders.clone(),
                        StatusCode: respStats.StatusCode() as i32,
                        Body: respStats.Body(&respHeaders),
                    },
                    CallStats: madmin::TraceCallStats {
                        Latency: (reqEndTime - respStats.StartTime).to_std().unwrap_or_default(),
                        InputBytes: inputBytes,
                        OutputBytes: respStats.Size() as isize,
                        TimeToFirstByte: respStats.TTFB(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            };

            globalTrace.Publish(t);
        }
    });
}

pub fn httpTrace(f: http::HandlerFunc, logBody: bool) -> http::HandlerFunc {
    return http::HandlerFunc::from_async(move |w: &mut dyn http::ResponseWriter, r: &mut http::Request| {
        let f = f.clone();
        Box::pin(async move {
            let tc = getTraceCtxt(&r.Context());
            let tc = match tc {
                None => {
                    // Tracing is not enabled for this request
                    f.ServeHTTP(w, r).await;
                    return;
                }
                Some(tc) => tc,
            };

            // TODO(port): runtime.FuncForPC(reflect.ValueOf(f).Pointer()).Name() -> HandlerFunc carries its name
            tc.SetFuncName(getOpName(&f.Name()));
            tc.RequestRecorder.as_ref().unwrap().SetLogBody(logBody);
            let rr = tc.ResponseRecorder.as_ref().unwrap();
            rr.SetLogAllBody(logBody);
            rr.SetLogErrBody(true);

            f.ServeHTTP(w, r).await;
        })
    });
}

pub fn httpTraceAll(f: http::HandlerFunc) -> http::HandlerFunc {
    return httpTrace(f, true);
}

pub fn httpTraceHdrs(f: http::HandlerFunc) -> http::HandlerFunc {
    return httpTrace(f, false);
}
