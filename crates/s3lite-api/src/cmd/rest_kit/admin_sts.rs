//! The kit of the STS handlers: the AWS STS API is not part of the administration API, it keeps its own endpoint (`POST /` on
//! the S3 endpoint) and its own formats: the request is a form (query and body), the replies are XML (the STS error format of
//! `stsErrorBody`), and the audit entry carries the claims of the credentials the handler made.
use super::admin::{AdminCall, AdminErr, AdminResult, audit, request_context, standard_headers};
use super::reply::set_header;
use super::req::RestReq;
use super::routes::Native;
use anyhow::anyhow;
use crate::cmd::content_type;
use crate::cmd::sts_errors::{
    ERR_STS_INTERNAL_ERROR, ERR_STS_INVALID_PARAMETER_VALUE, ERR_STS_UPSTREAM_ERROR, STSErrorCode,
    sts_error_body, sts_throttled_body,
};
use crate::cmd::sts_handlers::STS_LDAP_LOGIN_RETRY_AFTER_SEC;
use s3lite_services::cmd::{AppState, LifecycleSysHandle, STS_REQUEST_BODY_LIMIT, api, must_get_request_id, sts_log_if};
use s3lite_types::prelude::{Error, Result};
use s3lite_types::reloc::api_shapes::MIME_XML;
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
use crate::internal::logger;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use futures::future::BoxFuture;
use s3lite_time::Timestamp;
use s3lite_urlkit as url;
use std::collections::HashMap as StdHashMap;
use std::time::Instant;

/// What an STS handler returns: the reply and the claims of the credentials it made (they go to the audit entry).
pub type StsOut = (AdminResult, HashMap<String, serde_json::Value>);

/// A native handler of an STS route: like `native`, but the audit entry has the claims the handler returns, and the keys in
/// `filter` (secrets of the request: the LDAP password, the token) are left out of it. `api` names the call in the logs and
/// the audit entry.
pub fn sts_native<F>(app: &'static AppState, name: &'static str, api: &'static str, filter: &'static [&'static str], f: F) -> Native
where
    F: Fn(AdminCall) -> BoxFuture<'static, StsOut> + Send + Sync + 'static,
{
    sts_handler(app, (name, api, filter), Arc::new(f))
}

/// What an STS handler is, whatever closure made it: one body of code serves every route.
type StsHandler = Arc<dyn Fn(AdminCall) -> BoxFuture<'static, StsOut> + Send + Sync>;

fn sts_handler(app: &'static AppState, (name, api, filter): (&'static str, &'static str, &'static [&'static str]), f: StsHandler) -> Native {
    Arc::new(move |request: RestReq, vars: StdHashMap<String, String>| {
        let f = f.clone();
        Box::pin(async move {
            let (started, clock) = (Timestamp::now(), Instant::now());
            let request_id = must_get_request_id(started);
            let ctx = request_context(app.host_ports(), api, &request, &vars, &request_id);
            let head = request.head();
            let call = AdminCall::new(app, api, request, (ctx.clone(), vars));
            let (result, claims) = f(call).await;
            let mut response = match result {
                Ok(response) | Err(AdminErr(response)) => response,
            };
            standard_headers(&mut response, app.host_ports(), &request_id);
            let response = super::trace::named(name, response);
            audit(&ctx, &head, (claims, filter), &response, (started, clock));
            response
        })
    })
}

/// Whether the content type is the one of an HTML form (parameters of the type are ignored).
pub fn is_form_content_type(content_type: &str) -> bool {
    content_type.split(';').next().is_some_and(|media| media.trim().eq_ignore_ascii_case("application/x-www-form-urlencoded"))
}

/// The form of a request as `ParseForm` builds it: the values of a form body first (so they win on `Get`), then those of the
/// query. A malformed pair is the error, the values before it are kept by the parser but not returned.
pub fn sts_form_values(raw_query: &str, content_type: &str, body: &[u8]) -> Result<url::Values> {
    let mut form = url::Values::new();
    let mut error = None;
    if is_form_content_type(content_type) {
        let (post, extra) = url::parse_query_partial(&String::from_utf8_lossy(body));
        form.0.extend(post.0);
        error = extra;
    }
    let (query, extra) = url::parse_query_partial(raw_query);
    for (key, values) in query.0 {
        form.0.entry(key).or_default().extend(values);
    }
    match error.or(extra) {
        Some(error) => Err(error),
        None => Ok(form),
    }
}

/// An XML reply with the status.
fn xml_reply(status: u16, body: Vec<u8>) -> Response {
    let mut resp = Response::new(Body::from(body));
    *resp.status_mut() = ::http::StatusCode::from_u16(status).unwrap_or(::http::StatusCode::INTERNAL_SERVER_ERROR);
    set_header(&mut resp, "content-type", MIME_XML);
    resp
}

impl AdminCall {
    /// The body of a form post (empty for another content type), at most the limit of the STS requests.
    pub async fn sts_body(&mut self) -> Result<Bytes> {
        if !is_form_content_type(self.request.header("content-type")) {
            return Ok(Bytes::new());
        }
        let limit = usize::try_from(STS_REQUEST_BODY_LIMIT).unwrap_or(usize::MAX);
        self.request.body_bytes(limit).await.map_err(|error| if error.to_string().contains("length limit") { anyhow!("http: POST too large") } else { error })
    }

    /// The form of the request: its query and the body that `sts_body` read.
    pub(crate) fn sts_form(&self, body: &[u8]) -> Result<url::Values> {
        sts_form_values(self.request.uri.query().unwrap_or_default(), self.request.header("content-type"), body)
    }

    /// Reads the body and parses the form, or the reply of the failure.
    pub async fn sts_read_form(&mut self) -> std::result::Result<url::Values, AdminErr> {
        let body = self.sts_body().await.map_err(|error| self.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &error))?;
        self.sts_form(&body).map_err(|error| self.sts_fail(ERR_STS_INVALID_PARAMETER_VALUE, &error))
    }

    /// The id of the request, as the replies and the logs name it.
    pub(crate) fn request_id(&self) -> String {
        logger::get_req_info(&self.ctx).map(|info| info.request_id.clone()).unwrap_or_default()
    }

    /// The STS error reply of a code with the message of the error.
    pub(crate) fn sts_fail(&self, code: STSErrorCode, err: &Error) -> AdminErr {
        self.sts_fail_opt(code, Some(err))
    }

    /// The STS error reply of a code with a message of its own.
    pub(crate) fn sts_fail_msg(&self, code: STSErrorCode, message: impl std::fmt::Display) -> AdminErr {
        self.sts_fail_opt(code, Some(&anyhow!("{message}")))
    }

    /// The STS error reply of a code with the message of the error when there is one, else the description of the code.
    pub(crate) fn sts_fail_opt(&self, code: STSErrorCode, err: Option<&Error>) -> AdminErr {
        if code == ERR_STS_INTERNAL_ERROR || code == ERR_STS_UPSTREAM_ERROR {
            sts_log_if(&self.ctx, err, &[logger::ERROR_KIND]);
        }
        let (status, body) = sts_error_body(&self.request_id(), code, err);
        AdminErr(xml_reply(status, body))
    }

    /// The reply to a login that is throttled: 429 and the time to wait.
    pub(crate) fn sts_throttled(&self) -> AdminErr {
        let mut response = xml_reply(429, sts_throttled_body(&self.request_id()));
        set_header(&mut response, "retry-after", &STS_LDAP_LOGIN_RETRY_AFTER_SEC.to_string());
        AdminErr(response)
    }

    /// 200 with an XML body.
    pub(crate) fn ok_xml(&self, body: Vec<u8>) -> AdminResult {
        Ok(xml_reply(200, body))
    }
}
