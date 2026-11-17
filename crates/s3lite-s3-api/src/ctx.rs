//! The per-request context of an adapter call: the cancellation context with the request info the logger and the
//! authorization read, the request as the existing option builders and policy helpers expect it (headers, query,
//! host; the body of the request is the s3s input, never this copy) and the object layer.
//!
//! The access hook (`access::IamAccess::check`) builds the context once, authenticates the caller into its request
//! info and parks it in the request extensions as `Prepared`; `Cx::of` picks it up so an operation sees the identity
//! the hook resolved.
use crate::errors::{from_code, from_err};
use s3lite_ctx::Ctx;
use s3lite_http::internal::http::ConnMeta;
use s3lite_kernel::domain::kernel::miscutil::UTCNow;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{authorizeRequestWith, extractReqParams, mustGetRequestID, AppState, AuthCtx, ReqHead};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{APIErrorCode, ErrNone, ErrServerNotInitialized};
use s3lite_services::internal::logger;
use s3lite_services::vendor::net_http as nh;
use s3lite_urlkit as nu;
use s3s::{S3Request, S3Result};
use std::collections::HashMap;
use std::sync::Arc;

/// The id of the request, generated before s3s sees it (the response header carries the same value).
#[derive(Clone)]
pub(crate) struct RequestId(pub String);

/// The context the access hook built for the request (identity in its request info).
#[derive(Clone)]
pub(crate) struct Prepared {
    pub ctx: Ctx,
    pub shim: nh::Request,
    /// The same request as plain data (the policy condition values read it).
    pub head: Arc<ReqHead>,
    /// The process state, resolved once per request by the access hook.
    pub state: &'static AppState,
}

pub(crate) struct Cx {
    pub ctx: Ctx,
    pub shim: nh::Request,
    pub head: Arc<ReqHead>,
    pub objects: Arc<dyn ObjectLayer>,
    pub state: &'static AppState,
}

impl Cx {
    /// The context of an operation: the one the access hook prepared (with the caller in its request info and the
    /// process state it resolved).
    pub(crate) fn of<T>(_api: &str, req: &S3Request<T>, _bucket: &str, _object: &str) -> S3Result<Cx> {
        let prepared = req.extensions.get::<Prepared>().ok_or_else(|| from_code(ErrServerNotInitialized))?;
        let objects = prepared.state.infra.object_layer().ok_or_else(|| from_code(ErrServerNotInitialized))?;
        Ok(Cx { ctx: prepared.ctx.clone(), shim: prepared.shim.clone(), head: prepared.head.clone(), objects, state: prepared.state })
    }

    /// What authentication and authorization read, over the process state of this request.
    pub(crate) fn auth(&self) -> AuthCtx<'static> {
        AuthCtx::of(self.state)
    }

    /// An error of the object layer or of a helper, mapped through the API error table.
    pub(crate) fn fail(&self, err: &anyhow::Error) -> s3s::S3Error {
        from_err(&self.ctx, err)
    }

    /// The caller must be allowed `action` on the bucket (the access hook of the operations that authorize inside, at the
    /// point the old handler did).
    pub(crate) async fn require(&self, action: policy::Action) -> S3Result<()> {
        match authorizeRequestWith(&AuthCtx::of(self.state), &self.ctx, &self.shim, action).await {
            code if code == ErrNone => Ok(()),
            code => Err(from_code(code)),
        }
    }

    /// An error given as an API error code of the old table.
    pub(crate) fn deny(&self, code: APIErrorCode) -> s3s::S3Error {
        from_code(code)
    }
}

/// The request params of an event notification: the caller the access hook recorded in the request info, the region of the
/// site and the source of the request.
pub(crate) fn event_params(state: &AppState, ctx: &Ctx, shim: &nh::Request) -> HashMap<String, String> {
    let cred = logger::GetReqInfo(ctx).map(|info| info.Cred.get()).unwrap_or_default();
    extractReqParams(&cred, state.cfg.site.read().Region(), shim)
}

/// The facts of the connection a request arrived on (peer address, TLS state), as the server put them into the request
/// extensions; a request that did not come through the server loop (a test) has no peer and no TLS.
pub(crate) fn conn_of(extensions: &http::Extensions) -> ConnMeta {
    extensions.get::<ConnMeta>().cloned().unwrap_or_else(ConnMeta::detached)
}

/// The request as the old option builders expect it: method, URL with the parsed query, headers, host, and the peer address
/// and TLS state of its connection (`aws:SecureTransport` reads the latter).
pub(crate) fn shim_request(method: &http::Method, uri: &http::Uri, headers: &http::HeaderMap, conn: &ConnMeta) -> nh::Request {
    let raw = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/").to_string();
    let url = nu::ParseRequestURI(&raw).unwrap_or_default();
    let mut r = nh::Request::new(method.as_str(), url);
    for (k, v) in headers.iter() {
        r.Header.AddBytes(k.as_str(), v.as_bytes());
    }
    // HTTP/2 carries the host in :authority, HTTP/1 in the Host header
    r.Host = match r.Header.Get("Host") {
        host if !host.is_empty() => host,
        _ => uri.authority().map(|a| a.as_str().to_string()).unwrap_or_default(),
    };
    r.RequestURI = raw;
    r.RemoteAddr = conn.remote.clone();
    r.TLS = conn.tls.clone();
    r.ContentLength = r.Header.Get("Content-Length").parse::<i64>().unwrap_or(0);
    let _ = r.ParseForm();
    r
}

pub(crate) fn new_ctx(state: &AppState, api: &str, target: (&str, &str), shim: &nh::Request, id: Option<String>) -> Ctx {
    let info = logger::ReqInfo {
        DeploymentID: state.rt.deployment_id(),
        RequestID: id.unwrap_or_else(|| mustGetRequestID(UTCNow())),
        RemoteHost: shim.RemoteAddr.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_default(),
        Host: shim.Host.clone(),
        UserAgent: shim.Header.Get("User-Agent"),
        API: api.to_string(),
        BucketName: target.0.to_string().into(),
        ObjectName: target.1.to_string().into(),
        VersionID: shim.Form.Get("versionId").trim().to_string().into(),
        ..Default::default()
    };
    logger::SetReqInfo(&Ctx::background(), Arc::new(info))
}
