//! PORT OF go-src/cmd/http-tracer.go (200 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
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

// arcMut gives in-place mutable access to the value behind a shared Arc. The tracing data (TraceCtxt, the request and
// response recorders) is created per request, handed out as Arc<..> through the request context and mutated by the
// handler chain of that request only.
// TODO(compile): proper fix = interior-mutable fields (see .check/r5/requests.txt).
pub fn arcMut<T>(a: &Arc<T>) -> &mut T {
    // SAFETY: see above; the pointee outlives the borrow because the Arc does.
    unsafe { &mut *(Arc::as_ptr(a) as *mut T) }
}

// getTraceCtxt - ctx.Value(mcontext.ContextTraceKey).(*mcontext.TraceCtxt)
pub fn getTraceCtxt(ctx: &context::Context) -> Option<Arc<mcontext::TraceCtxt>> {
    ctx.Value::<Arc<mcontext::TraceCtxt>>(&mcontext::ContextTraceKey)
}

pub fn traceCtxtMut(tc: &Arc<mcontext::TraceCtxt>) -> &mut mcontext::TraceCtxt {
    arcMut(tc)
}

pub fn traceRecorderMut(rr: &Option<Arc<xhttp::ResponseRecorder>>) -> &mut xhttp::ResponseRecorder {
    arcMut(rr.as_ref().unwrap())
}

// Reader over a shared RequestRecorder (the request body replacement installed by httpTracerMiddleware).
struct sharedRequestRecorder(Arc<xhttp::RequestRecorder>);
// SAFETY: the recorder is only read by the single handler task serving the request.
unsafe impl Send for sharedRequestRecorder {}
impl std::io::Read for sharedRequestRecorder {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        arcMut(&self.0).Read(p)
    }
}

// http.ResponseWriter over a shared ResponseRecorder.
struct sharedResponseRecorder(Arc<xhttp::ResponseRecorder>);
impl http::ResponseWriter for sharedResponseRecorder {
    fn Header(&mut self) -> &mut http::Header {
        http::ResponseWriter::Header(arcMut(&self.0))
    }
    fn Write(&mut self, b: &[u8]) -> Result<usize> {
        http::ResponseWriter::Write(arcMut(&self.0), b)
    }
    fn WriteHeader(&mut self, statusCode: i32) {
        http::ResponseWriter::WriteHeader(arcMut(&self.0), statusCode)
    }
    fn as_flusher(&mut self) -> Option<&mut dyn http::Flusher> {
        http::ResponseWriter::as_flusher(arcMut(&self.0))
    }
    fn as_hijacker(&mut self) -> Option<&mut dyn http::Hijacker> {
        http::ResponseWriter::as_hijacker(arcMut(&self.0))
    }
    fn trackedHeaderWritten(&self) -> Option<bool> {
        http::ResponseWriter::trackedHeaderWritten(&*self.0)
    }
    fn HeaderSnapshot(&self) -> Option<http::Header> {
        http::ResponseWriter::HeaderSnapshot(&*self.0)
    }
}

// If trace is enabled, execute the request if it is traced by other handlers
// otherwise, generate a trace event with request information but no response.
pub fn httpTracerMiddleware(h: http::Handler) -> http::Handler {
    return http::HandlerFunc::new(move |w: http::ResponseWriterHandle, mut r: http::Request| {
        let h = h.clone();
        async move {
            // Setup a http request response recorder - this is needed for
            // http stats requests and audit if enabled.
            let respRecorder = Arc::new(xhttp::NewResponseRecorder(Box::new(w.clone())));

            // Setup a http request body recorder
            let reqRecorder = Arc::new(xhttp::RequestRecorder { Reader: Box::new(r.Body.clone()), LogBody: false, buf: Vec::new(), bytesRead: 0 });
            r.Body = http::Body::from_reader(sharedRequestRecorder(reqRecorder.clone()));

            // Create tracing data structure and associate it to the request context
            let tc = mcontext::TraceCtxt {
                AmzReqID: w.Header().Get(xhttp::AmzRequestID),
                RequestRecorder: Some(reqRecorder.clone()),
                ResponseRecorder: Some(respRecorder.clone()),
                ..Default::default()
            };
            let tc = Arc::new(tc);

            r = r.WithContext(context::WithValue(r.Context(), mcontext::ContextTraceKey, tc.clone()));

            let reqStartTime = chrono::Utc::now();
            let mut sw = sharedResponseRecorder(respRecorder.clone());
            h.ServeHTTP(&mut sw, r.clone()).await;
            let reqEndTime = chrono::Utc::now();

            if globalTrace.NumSubscribers(madmin::TraceS3 | madmin::TraceInternal) == 0 {
                // no subscribers nothing to trace.
                return;
            }

            let mut tt = madmin::TraceInternal;
            if tc.FuncName.starts_with("s3.") {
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
            let mut inputBytes = reqRecorder.Size() as isize;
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
            let mut funcName = tc.FuncName.clone();
            if funcName == "" {
                funcName = "<unknown>".to_string();
            }

            let t = madmin::TraceInfo {
                TraceType: tt,
                FuncName: funcName,
                NodeName: nodeName,
                Time: reqStartTime,
                Duration: (reqEndTime - respRecorder.StartTime).to_std().unwrap_or_default(),
                Path: reqPath.clone(),
                Bytes: (inputBytes + respRecorder.Size() as isize) as i64,
                HTTP: Some(madmin::TraceHTTPStats {
                    ReqInfo: madmin::TraceRequestInfo {
                        Time: reqStartTime,
                        Proto: r.Proto.clone(),
                        Method: r.Method.clone(),
                        RawQuery: redactLDAPPwd(&r.URL.RawQuery),
                        Client: handlers::GetSourceIP(&r),
                        Headers: reqHeaders,
                        Path: reqPath,
                        Body: reqRecorder.Data().to_vec(),
                    },
                    RespInfo: madmin::TraceResponseInfo {
                        Time: reqEndTime,
                        Headers: http::ResponseWriter::Header(arcMut(&respRecorder)).Clone(),
                        StatusCode: respRecorder.StatusCode as i32,
                        Body: arcMut(&respRecorder).Body(),
                    },
                    CallStats: madmin::TraceCallStats {
                        Latency: (reqEndTime - respRecorder.StartTime).to_std().unwrap_or_default(),
                        InputBytes: inputBytes,
                        OutputBytes: respRecorder.Size() as isize,
                        TimeToFirstByte: respRecorder.TTFB(),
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
            let tcm = traceCtxtMut(&tc);
            tcm.FuncName = getOpName(&f.Name());
            arcMut(tcm.RequestRecorder.as_ref().unwrap()).LogBody = logBody;
            traceRecorderMut(&tcm.ResponseRecorder).LogAllBody = logBody;
            traceRecorderMut(&tcm.ResponseRecorder).LogErrBody = true;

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
