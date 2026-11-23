//! The kit of the native handlers of the admin-class surfaces (admin, KMS, STS): a handler is an
//! `async fn(&self, AdminCall) -> AdminResult`, registered with [`native`] on a route of the route table. The call carries the
//! request view, the request context (with the `ReqInfo` the loggers read), the route variables and the helpers that
//! authenticate (SigV4, as before), build the replies in the JSON error format of administration and finish the audit.
//!
//! Errors are values: `?` on an `AdminErr` ends the handler with that reply.
use axum::http::header;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{
    AppState, AuthCtx, AuthPorts, HostPorts, IntoAdminActions, PoolDecommissionControl, ReqHead,
    SRV_STORE_NAME, SrDepsPorts, TierLookup, api, check_admin_request_auth_with, host,
    must_get_claims_from_head_with, must_get_request_id, new_context, rt, to_admin_api_err,
};
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_errors::{
    APIError, APIErrorCode, ERROR_CODES, ERR_ACCESS_DENIED, ERR_INTERNAL_ERROR,
    ERR_INVALID_REQUEST, ERR_NONE, ERR_SERVER_NOT_INITIALIZED,
};
use s3lite_xl_storage::host::XlStorageHost;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use super::reply::{json_error, set_header};
use super::req::RestReq;
use super::trace::named;
use super::routes::Native;
use crate::internal::auth;
use crate::internal::logger;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::body::Body;
use axum::response::Response;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap as StdHashMap;
use std::time::Instant;

/// A reply that ends a handler (an error reply).
pub struct AdminErr(pub Response);

/// What a native admin handler returns.
pub type AdminResult = std::result::Result<Response, AdminErr>;

/// One request of a native handler.
pub struct AdminCall {
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
    /// The name of the API in logs and traces (`KMSStatus`).
    pub api: &'static str,
    pub request: RestReq,
    /// The request context, with the request info the loggers read.
    pub ctx: Ctx,
    /// Path and query variables captured by the route.
    pub vars: StdHashMap<String, String>,
    /// The head of the request as plain data (authentication and the policy condition values read it).
    pub head: ReqHead,
}

impl AdminCall {
    pub fn new(app: &'static AppState, api: &'static str, rest_request: RestReq, (ctx, vars): (Ctx, StdHashMap<String, String>)) -> AdminCall {
        let head = rest_request.head();
        AdminCall { app, host: app.host_ports(), api, request: rest_request, ctx, vars, head }
    }

    /// A query parameter (first value), else the route variable of that name, else "".
    pub fn form(&self, key: &str) -> String {
        Some(self.request.form(key)).filter(|value| !value.is_empty()).unwrap_or_else(|| self.var(key))
    }

    /// A route variable or "".
    pub fn var(&self, key: &str) -> String {
        self.vars.get(key).cloned().unwrap_or_default()
    }

    /// What authentication and authorization read.
    pub fn auth_ctx(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.app)
    }

    /// Reads the request body, at most `limit` bytes.
    pub async fn body(&mut self, limit: usize) -> std::result::Result<bytes::Bytes, AdminErr> {
        self.request.body_bytes(limit).await.map_err(|error| self.fail_text(ERR_INVALID_REQUEST, &error.to_string()))
    }

    /// Authenticates the request (SigV4) for one of the actions and returns the object layer and the credentials of the
    /// caller. The first action the caller is allowed gives the answer; a denial for all gives AccessDenied.
    pub async fn auth(&self, actions: impl IntoAdminActions) -> std::result::Result<(Arc<dyn ObjectLayer>, auth::Credentials), AdminErr> {
        let Some(object_api) = self.app.infra.object_layer().filter(|_| self.app.notify.notification_sys.is_some()) else {
            return Err(self.fail(ERR_SERVER_NOT_INITIALIZED));
        };
        let auth_ctx = self.auth_ctx();
        for action in actions.into_actions() {
            let (cred, error) = check_admin_request_auth_with(&auth_ctx, &self.ctx, &self.head, action, "").await;
            match error {
                ERR_NONE => return Ok((object_api, cred)),
                ERR_ACCESS_DENIED => continue, // try another
                _ => return Err(self.fail(error)),
            }
        }
        Err(self.fail(ERR_ACCESS_DENIED))
    }

    /// The JSON error reply of an API error code.
    pub fn fail(&self, code: APIErrorCode) -> AdminErr {
        self.fail_api(self.api_error(code))
    }

    /// The table entry of an API error code, worded with the region of the site where the table does (a malformed
    /// authorization header names the expected region).
    fn api_error(&self, code: APIErrorCode) -> APIError {
        ERROR_CODES.to_api_err_with_region(code, None, &self.host.site.snapshot().region())
    }

    pub(crate) fn fail_api(&self, error: APIError) -> AdminErr {
        AdminErr(json_error(&self.ctx, error, self.request.uri.path()))
    }

    /// An API error code with a message of its own.
    pub(crate) fn fail_text(&self, code: APIErrorCode, text: &str) -> AdminErr {
        let mut error = self.api_error(code);
        error.description = text.to_string();
        self.fail_api(error)
    }

    /// The error reply of an error: its admin API error (typed errors keep their code).
    pub(crate) fn fail_err(&self, err: &Error) -> AdminErr {
        self.fail_api(to_admin_api_err(&self.ctx, err))
    }

    /// 200 with a JSON body.
    pub(crate) fn ok_bytes(&self, body: Vec<u8>) -> AdminResult {
        let mut resp = Response::new(Body::from(body));
        set_header(&mut resp, "content-type", "application/json");
        Ok(resp)
    }

    /// 200 with the JSON encoding of the value.
    pub(crate) fn ok_json<T: serde::Serialize>(&self, value: &T) -> AdminResult {
        match serde_json::to_vec(value) {
            Ok(body) => self.ok_bytes(body),
            Err(error) => Err(self.fail_text(ERR_INTERNAL_ERROR, &error.to_string())),
        }
    }

    /// 200 without a body.
    pub fn ok(&self) -> AdminResult {
        Ok(Response::new(Body::empty()))
    }
}

/// The headers every reply of these surfaces carries.
pub(super) fn standard_headers(resp: &mut Response, rt: HostPorts<'_>, request_id: &str) {
    set_header(resp, "server", SRV_STORE_NAME);
    set_header(resp, "accept-ranges", "bytes");
    set_header(resp, "x-xss-protection", "1; mode=block"); // Prevents against XSS attacks
    set_header(resp, "x-content-type-options", "nosniff"); // Prevent mime-sniff
    set_header(resp, "strict-transport-security", "max-age=31536000; includeSubDomains"); // HSTS mitigates variants of MITM attacks
    set_header(resp, "x-amz-request-id", request_id);
    if !rt.node.local_node_name().is_empty() {
        set_header(resp, "x-amz-id-2", rt.node.local_node_name_hex().as_str());
    }
}

/// The audit entry of a finished call: the claims of the call with the keys to leave out, and when the call started.
pub(super) fn audit(ctx: &Ctx, head: &ReqHead, (claims, filter): (HashMap<String, serde_json::Value>, &[&str]), resp: &Response, (started, clock): (Timestamp, Instant)) {
    let output = resp.headers().get("content-length").and_then(|header| header.to_str().ok()).and_then(|header| header.parse::<i64>().ok()).unwrap_or(-1);
    let info = logger::ResponseInfo { status_code: resp.status().as_u16(), output_bytes: output, header_bytes: 0, start_time: started, ttfb: clock.elapsed() };
    logger::audit_log_with(ctx, Some((head, resp.headers())), (claims, filter), Some(info));
}

/// Like [`native`], for the routes that need the object layer: they answer ServerNotInitialized before the handler runs (the
/// check `adminMiddleware` did for every route without the noObjLayer flag).
pub fn native_checked<F>(app: &'static AppState, name: &'static str, f: F) -> Native
where
    F: Fn(AdminCall) -> BoxFuture<'static, AdminResult> + Send + Sync + 'static,
{
    native_handler(app, name, checked_handler(Arc::new(f)))
}

/// What a native handler is, whatever closure made it: one body of code serves every route.
pub(super) type Handler = Arc<dyn Fn(AdminCall) -> BoxFuture<'static, AdminResult> + Send + Sync>;

/// The handler that answers ServerNotInitialized until the object layer and the notification system are there.
fn checked_handler(handler: Handler) -> Handler {
    Arc::new(move |call: AdminCall| -> BoxFuture<'static, AdminResult> {
        if call.app.infra.object_layer().is_none() || call.app.notify.notification_sys.is_none() {
            return Box::pin(std::future::ready(Err(call.fail(ERR_SERVER_NOT_INITIALIZED))));
        }
        handler(call)
    })
}

/// A native handler for a route: builds the call (request context and all), runs the handler, adds the standard headers
/// and logs the audit entry.
pub fn native<F>(app: &'static AppState, name: &'static str, f: F) -> Native
where
    F: Fn(AdminCall) -> BoxFuture<'static, AdminResult> + Send + Sync + 'static,
{
    native_handler(app, name, Arc::new(f))
}

fn native_handler(app: &'static AppState, name: &'static str, f: Handler) -> Native {
    Arc::new(move |request: RestReq, vars: StdHashMap<String, String>| {
        let f = f.clone();
        Box::pin(async move {
            let (started, clock) = (Timestamp::now(), Instant::now());
            let request_id = must_get_request_id(started);
            let api = name.rsplit('.').next().unwrap_or(name);
            let api = api.strip_suffix("Handler").unwrap_or(api);
            let ctx = request_context(app.host_ports(), api, &request, &vars, &request_id);
            let head = request.head();
            let call = AdminCall::new(app, api, request, (ctx.clone(), vars));
            let claims = must_get_claims_from_head_with(&AuthCtx::of(app), &call.head);
            let mut response = match f(call).await {
                Ok(response) | Err(AdminErr(response)) => response,
            };
            standard_headers(&mut response, app.host_ports(), &request_id);
            let response = named(name, response);
            audit(&ctx, &head, (claims, &[]), &response, (started, clock));
            response
        })
    })
}

/// The request context of a call: the request info (API name, request id, caller address, host, bucket and object of the
/// route) that the loggers and the audit read.
pub(super) fn request_context(host: HostPorts<'static>, name: &str, rest_request: &RestReq, vars: &StdHashMap<String, String>, request_id: &str) -> Ctx {
    new_context(host, &rest_request.ctx, &rest_request.head(), &vars.clone().into_iter().collect(), (name, request_id))
}
