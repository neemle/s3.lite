//! The kit of the STS handlers: the AWS STS API is not part of the administration API, it keeps its own endpoint (`POST /` on
//! the S3 endpoint) and its own formats: the request is a form (query and body), the replies are XML (the STS error format of
//! `stsErrorBody`), and the audit entry carries the claims of the credentials the handler made.
use super::admin::{AdminCall, AdminErr, AdminResult, audit, request_context, standard_headers};
use super::reply::set_header;
use super::req::RestReq;
use super::routes::Native;
use super::super::*;
use crate::internal::logger;
use crate::prelude::*;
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
    let f = Arc::new(f);
    Arc::new(move |r: RestReq, vars: StdHashMap<String, String>| {
        let f = f.clone();
        Box::pin(async move {
            let (started, clock) = (Timestamp::now(), Instant::now());
            let requestID = mustGetRequestID(started);
            let ctx = request_context(api, &r, &vars, &requestID);
            let call = AdminCall { app, api, r, ctx: ctx.clone(), vars };
            let shim = call.shim();
            let (result, claims) = f(call).await;
            let mut resp = match result {
                Ok(resp) | Err(AdminErr(resp)) => resp,
            };
            standard_headers(&mut resp, app, &requestID);
            let resp = super::trace::named(name, resp);
            audit(&ctx, &shim, (claims, filter), &resp, (started, clock));
            resp
        })
    })
}

/// Whether the content type is the one of an HTML form (parameters of the type are ignored).
pub fn isFormContentType(contentType: &str) -> bool {
    contentType.split(';').next().is_some_and(|media| media.trim().eq_ignore_ascii_case("application/x-www-form-urlencoded"))
}

/// The form of a request as `ParseForm` builds it: the values of a form body first (so they win on `Get`), then those of the
/// query. A malformed pair is the error, the values before it are kept by the parser but not returned.
pub fn stsFormValues(rawQuery: &str, contentType: &str, body: &[u8]) -> Result<url::Values> {
    let mut form = url::Values::new();
    let mut err = None;
    if isFormContentType(contentType) {
        let (post, e) = url::ParseQueryPartial(&String::from_utf8_lossy(body));
        form.0.extend(post.0);
        err = e;
    }
    let (query, e) = url::ParseQueryPartial(rawQuery);
    for (key, values) in query.0 {
        form.0.entry(key).or_default().extend(values);
    }
    match err.or(e) {
        Some(err) => Err(err),
        None => Ok(form),
    }
}

/// An XML reply with the status.
fn xml_reply(status: u16, body: Vec<u8>) -> Response {
    let mut resp = Response::new(Body::from(body));
    *resp.status_mut() = ::http::StatusCode::from_u16(status).unwrap_or(::http::StatusCode::INTERNAL_SERVER_ERROR);
    set_header(&mut resp, "content-type", mimeXML);
    resp
}

impl AdminCall {
    /// The body of a form post (empty for another content type), at most the limit of the STS requests.
    pub async fn sts_body(&mut self) -> Result<Bytes> {
        if !isFormContentType(self.r.header("content-type")) {
            return Ok(Bytes::new());
        }
        let limit = usize::try_from(stsRequestBodyLimit).unwrap_or(usize::MAX);
        self.r.body_bytes(limit).await.map_err(|err| if err.to_string().contains("length limit") { anyhow!("http: POST too large") } else { err })
    }

    /// The form of the request: its query and the body that `sts_body` read.
    pub fn sts_form(&self, body: &[u8]) -> Result<url::Values> {
        stsFormValues(self.r.uri.query().unwrap_or_default(), self.r.header("content-type"), body)
    }

    /// Reads the body and parses the form, or the reply of the failure.
    pub async fn sts_read_form(&mut self) -> std::result::Result<url::Values, AdminErr> {
        let body = self.sts_body().await.map_err(|err| self.sts_fail(ErrSTSInvalidParameterValue, &err))?;
        self.sts_form(&body).map_err(|err| self.sts_fail(ErrSTSInvalidParameterValue, &err))
    }

    /// The request as the shim sees it for the helpers shared with the S3 handlers: the head, the body that was read and the
    /// form (when it is parsed).
    pub fn sts_shim(&self, body: &Bytes, form: Option<&url::Values>) -> crate::vendor::net_http::Request {
        let mut shim = self.shim();
        shim.Body = crate::vendor::net_http::Body::from_bytes(body.to_vec());
        if let Some(form) = form {
            shim.Form = form.clone();
        }
        shim
    }

    /// The id of the request, as the replies and the logs name it.
    pub fn request_id(&self) -> String {
        logger::GetReqInfo(&self.ctx).map(|info| info.RequestID.clone()).unwrap_or_default()
    }

    /// The STS error reply of a code with the message of the error.
    pub fn sts_fail(&self, code: STSErrorCode, err: &Error) -> AdminErr {
        self.sts_fail_opt(code, Some(err))
    }

    /// The STS error reply of a code with a message of its own.
    pub fn sts_fail_msg(&self, code: STSErrorCode, message: impl std::fmt::Display) -> AdminErr {
        self.sts_fail_opt(code, Some(&anyhow!("{message}")))
    }

    /// The STS error reply of a code, with the description of the code.
    pub fn sts_fail_code(&self, code: STSErrorCode) -> AdminErr {
        self.sts_fail_opt(code, None)
    }

    /// The STS error reply of a code with the message of the error when there is one, else the description of the code.
    pub fn sts_fail_opt(&self, code: STSErrorCode, err: Option<&Error>) -> AdminErr {
        if code == ErrSTSInternalError || code == ErrSTSUpstreamError {
            stsLogIf(&self.ctx, err, &[logger::ErrorKind]);
        }
        let (status, body) = stsErrorBody(&self.request_id(), code, err);
        AdminErr(xml_reply(status, body))
    }

    /// The reply to a login that is throttled: 429 and the time to wait.
    pub fn sts_throttled(&self) -> AdminErr {
        let mut resp = xml_reply(429, stsThrottledBody(&self.request_id()));
        set_header(&mut resp, "retry-after", &stsLDAPLoginRetryAfterSec.to_string());
        AdminErr(resp)
    }

    /// 200 with an XML body.
    pub fn ok_xml(&self, body: Vec<u8>) -> AdminResult {
        Ok(xml_reply(200, body))
    }
}
