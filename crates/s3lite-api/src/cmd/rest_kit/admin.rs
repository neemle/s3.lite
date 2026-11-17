//! The kit of the native handlers of the admin-class surfaces (admin, KMS, STS): a handler is an
//! `async fn(&self, AdminCall) -> AdminResult`, registered with [`native`] on a route of the route table. The call carries the
//! request view, the request context (with the `ReqInfo` the loggers read), the route variables and the helpers that
//! authenticate (SigV4, as before), build the replies in the JSON error format of administration and finish the audit.
//!
//! Errors are values: `?` on an `AdminErr` ends the handler with that reply.
use super::super::*;
use super::reply::{json_error, set_header};
use super::req::RestReq;
use super::trace::named;
use super::routes::Native;
use crate::internal::auth;
use crate::internal::logger;
use crate::prelude::*;
use axum::body::Body;
use axum::response::{IntoResponse, Response};
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap as StdHashMap;
use std::time::Instant;

/// A reply that ends a handler (an error reply).
pub struct AdminErr(pub Response);

impl IntoResponse for AdminErr {
    fn into_response(self) -> Response {
        self.0
    }
}

/// What a native admin handler returns.
pub type AdminResult = std::result::Result<Response, AdminErr>;

/// One request of a native handler.
pub struct AdminCall {
    pub app: &'static AppState,
    /// The name of the API in logs and traces (`KMSStatus`).
    pub api: &'static str,
    pub r: RestReq,
    /// The request context, with the request info the loggers read.
    pub ctx: Ctx,
    /// Path and query variables captured by the route.
    pub vars: StdHashMap<String, String>,
    /// The head of the request as plain data (authentication and the policy condition values read it).
    pub head: ReqHead,
}

impl AdminCall {
    pub fn new(app: &'static AppState, api: &'static str, r: RestReq, (ctx, vars): (Ctx, StdHashMap<String, String>)) -> AdminCall {
        let head = r.head();
        AdminCall { app, api, r, ctx, vars, head }
    }

    /// A query parameter (first value), else the route variable of that name, else "".
    pub fn form(&self, key: &str) -> String {
        Some(self.r.form(key)).filter(|v| !v.is_empty()).unwrap_or_else(|| self.var(key))
    }

    /// A route variable or "".
    pub fn var(&self, key: &str) -> String {
        self.vars.get(key).cloned().unwrap_or_default()
    }

    /// What authentication and authorization read.
    pub fn auth_ctx(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.app)
    }

    /// The claims of the session token of the request.
    pub fn claims(&self) -> HashMap<String, serde_json::Value> {
        mustGetClaimsFromHeadWith(&self.auth_ctx(), &self.head)
    }

    /// Reads the request body, at most `limit` bytes.
    pub async fn body(&mut self, limit: usize) -> std::result::Result<bytes::Bytes, AdminErr> {
        self.r.body_bytes(limit).await.map_err(|err| self.fail_text(ErrInvalidRequest, &err.to_string()))
    }

    /// Authenticates the request (SigV4) for one of the actions and returns the object layer and the credentials of the
    /// caller. The first action the caller is allowed gives the answer; a denial for all gives AccessDenied.
    pub async fn auth(&self, actions: impl IntoAdminActions) -> std::result::Result<(Arc<dyn ObjectLayer>, auth::Credentials), AdminErr> {
        let Some(objectAPI) = self.app.infra.object_layer().filter(|_| self.app.notify.notification_sys.is_some()) else {
            return Err(self.fail(ErrServerNotInitialized));
        };
        let authCtx = self.auth_ctx();
        for action in actions.into_actions() {
            let (cred, err) = checkAdminRequestAuthWith(&authCtx, &self.ctx, &self.head, action, "").await;
            match err {
                ErrNone => return Ok((objectAPI, cred)),
                ErrAccessDenied => continue, // try another
                _ => return Err(self.fail(err)),
            }
        }
        Err(self.fail(ErrAccessDenied))
    }

    /// The JSON error reply of an API error code.
    pub fn fail(&self, code: APIErrorCode) -> AdminErr {
        self.fail_api(self.api_error(code))
    }

    /// The table entry of an API error code, worded with the region of the site where the table does (a malformed
    /// authorization header names the expected region).
    fn api_error(&self, code: APIErrorCode) -> APIError {
        errorCodes.ToAPIErrWithRegion(code, None, &self.app.cfg.site.read().Region())
    }

    pub fn fail_api(&self, err: APIError) -> AdminErr {
        AdminErr(json_error(&self.ctx, err, self.r.uri.path()))
    }

    /// An API error code with a message of its own.
    pub fn fail_text(&self, code: APIErrorCode, text: &str) -> AdminErr {
        let mut err = self.api_error(code);
        err.Description = text.to_string();
        self.fail_api(err)
    }

    /// The error reply of an error: its admin API error (typed errors keep their code).
    pub fn fail_err(&self, err: &Error) -> AdminErr {
        self.fail_api(toAdminAPIErr(&self.ctx, err))
    }

    /// 200 with a JSON body.
    pub fn ok_bytes(&self, body: Vec<u8>) -> AdminResult {
        let mut resp = Response::new(Body::from(body));
        set_header(&mut resp, "content-type", "application/json");
        Ok(resp)
    }

    /// 200 with the JSON encoding of the value.
    pub fn ok_json<T: serde::Serialize>(&self, v: &T) -> AdminResult {
        match serde_json::to_vec(v) {
            Ok(body) => self.ok_bytes(body),
            Err(err) => Err(self.fail_text(ErrInternalError, &err.to_string())),
        }
    }

    /// 200 without a body.
    pub fn ok(&self) -> AdminResult {
        Ok(Response::new(Body::empty()))
    }

    /// 204.
    pub fn no_content(&self) -> AdminResult {
        Ok(http::StatusCode::NO_CONTENT.into_response())
    }
}

/// The headers every reply of these surfaces carries.
pub(super) fn standard_headers(resp: &mut Response, app: &AppState, requestID: &str) {
    set_header(resp, "server", SrvStoreName);
    set_header(resp, "accept-ranges", "bytes");
    set_header(resp, "x-xss-protection", "1; mode=block"); // Prevents against XSS attacks
    set_header(resp, "x-content-type-options", "nosniff"); // Prevent mime-sniff
    set_header(resp, "strict-transport-security", "max-age=31536000; includeSubDomains"); // HSTS mitigates variants of MITM attacks
    set_header(resp, "x-amz-request-id", requestID);
    if !app.rt.local_node_name.read().is_empty() {
        set_header(resp, "x-amz-id-2", app.rt.local_node_name_hex.read().as_str());
    }
}

/// The audit entry of a finished call (the loggers still take the shim request and writer): the claims of the call with the
/// keys to leave out, and when the call started.
pub(super) fn audit(ctx: &Ctx, shim: &crate::vendor::net_http::Request, (claims, filter): (HashMap<String, serde_json::Value>, &[&str]), resp: &Response, (started, clock): (Timestamp, Instant)) {
    let mut w = crate::vendor::net_http::BufferedResponseWriter {
        HeaderMap: crate::vendor::net_http::Header::new(),
        Code: i32::from(resp.status().as_u16()),
        Body: Vec::new(),
        wroteHeader: true,
        Flushed: false,
    };
    for (k, v) in resp.headers() {
        w.HeaderMap.AddBytes(k.as_str(), v.as_bytes());
    }
    let output = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
    let info = logger::ResponseInfo { StatusCode: resp.status().as_u16(), OutputBytes: output, HeaderBytes: 0, StartTime: started, TTFB: clock.elapsed() };
    logger::AuditLogWith(ctx, Some(&w), Some(shim), (claims, filter), Some(info));
}

/// Like [`native`], for the routes that need the object layer: they answer ServerNotInitialized before the handler runs (the
/// check `adminMiddleware` did for every route without the noObjLayer flag).
pub fn native_checked<F>(app: &'static AppState, name: &'static str, f: F) -> Native
where
    F: Fn(AdminCall) -> BoxFuture<'static, AdminResult> + Send + Sync + 'static,
{
    native(app, name, move |c: AdminCall| -> BoxFuture<'static, AdminResult> {
        if c.app.infra.object_layer().is_none() || c.app.notify.notification_sys.is_none() {
            return Box::pin(std::future::ready(Err(c.fail(ErrServerNotInitialized))));
        }
        f(c)
    })
}

/// A native handler for a route: builds the call (request context and all), runs the handler, adds the standard headers
/// and logs the audit entry.
pub fn native<F>(app: &'static AppState, name: &'static str, f: F) -> Native
where
    F: Fn(AdminCall) -> BoxFuture<'static, AdminResult> + Send + Sync + 'static,
{
    let f = Arc::new(f);
    Arc::new(move |r: RestReq, vars: StdHashMap<String, String>| {
        let f = f.clone();
        Box::pin(async move {
            let (started, clock) = (Timestamp::now(), Instant::now());
            let requestID = mustGetRequestID(started);
            let api = name.rsplit('.').next().unwrap_or(name);
            let api = api.strip_suffix("Handler").unwrap_or(api);
            let ctx = request_context(app, api, &r, &vars, &requestID);
            let shim = logger_request(&r, &vars, &ctx);
            let call = AdminCall::new(app, api, r, (ctx.clone(), vars));
            let claims = mustGetClaimsFromHeadWith(&AuthCtx::of(app), &call.head);
            let mut resp = match f(call).await {
                Ok(resp) | Err(AdminErr(resp)) => resp,
            };
            standard_headers(&mut resp, app, &requestID);
            let mut resp = named(name, resp);
            audit(&ctx, &shim, (claims, &[]), &resp, (started, clock));
            resp
        })
    })
}

/// The request as the loggers read it (they still take the shim request): the head, with the route variables and the context
/// of the call.
pub(super) fn logger_request(r: &RestReq, vars: &StdHashMap<String, String>, ctx: &Ctx) -> crate::vendor::net_http::Request {
    let mut shim = r.to_shim();
    shim.muxVars = vars.clone().into_iter().collect();
    shim.SetContext(ctx.clone());
    shim
}

/// The request context of a call: the request info (API name, request id, caller address, host, bucket and object of the
/// route) that the loggers and the audit read.
pub(super) fn request_context(app: &AppState, name: &str, r: &RestReq, vars: &StdHashMap<String, String>, requestID: &str) -> Ctx {
    let mut shim = r.to_shim();
    shim.muxVars = vars.clone().into_iter().collect();
    let mut w = crate::vendor::net_http::BufferedResponseWriter { HeaderMap: crate::vendor::net_http::Header::new(), Code: 0, Body: Vec::new(), wroteHeader: false, Flushed: false };
    w.HeaderMap.Set(crate::internal::http::AmzRequestID, requestID);
    newContext(app, &mut shim, &mut w, name)
}
