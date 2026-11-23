//! The per-request context of an adapter call: the cancellation context with the request info the logger and the
//! authorization read, the request head the option builders and policy helpers read (headers, query, host; the body of the
//! request is the s3s input, never this copy) and the object layer.
//!
//! The access hook (`access::IamAccess::check`) builds the context once, authenticates the caller into its request
//! info and parks it in the request extensions as `Prepared`; `Cx::of` picks it up so an operation sees the identity
//! the hook resolved.
use s3lite_services::cmd::HostPorts;
use s3lite_services::cmd::RuntimeState;
use s3lite_services::cmd::ConfigState;
use crate::errors::{from_code, from_err};
use s3lite_ctx::Ctx;
use s3lite_http::internal::http::ConnMeta;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::cmd::{authorize_request_with, extract_req_params, must_get_request_id, AppState, AuthCtx, NotInitialized, ReqHead};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_NONE};
use s3lite_services::internal::logger;
use s3lite_services::internal::http as xhttp;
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
    /// The head of the request (the option builders and the policy condition values read it).
    pub head: Arc<ReqHead>,
    /// The process state, resolved once per request by the access hook.
    pub state: &'static AppState,
    pub host: HostPorts<'static>,
}

impl Prepared {
    /// The context the access hook (or the form of a POST) parked in the extensions of the request.
    pub(crate) fn of(extensions: &http::Extensions) -> &Prepared {
        extensions.get::<Prepared>().unwrap_or_else(|| std::panic::panic_any(NotInitialized::of::<Prepared>()))
    }
}

pub(crate) struct Cx {
    pub ctx: Ctx,
    pub head: Arc<ReqHead>,
    pub objects: Arc<dyn ObjectLayer>,
    pub state: &'static AppState,
    pub host: HostPorts<'static>,
}

impl Cx {
    /// The context of an operation: the one the access hook prepared (with the caller in its request info and the
    /// process state it resolved). An operation never runs without the hook and without an object layer; a request that
    /// did, is answered as a service that is not installed yet (see `stack::panicked`).
    pub(crate) fn of<T>(request: &S3Request<T>) -> Cx {
        let prepared = Prepared::of(&request.extensions);
        let objects = prepared.state.infra.object_layer().unwrap_or_else(|| std::panic::panic_any(NotInitialized::of::<Arc<dyn ObjectLayer>>()));
        Cx { ctx: prepared.ctx.clone(), head: prepared.head.clone(), objects, state: prepared.state, host: prepared.host }
    }

    /// The record of the request the access hook made (the caller, the names of the target, the tags of the audit log).
    pub(crate) fn info(&self) -> Arc<logger::ReqInfo> {
        logger::request_info(&self.ctx)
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
        match authorize_request_with(&AuthCtx::of(self.state), &self.ctx, &self.head, action).await {
            code if code == ERR_NONE => Ok(()),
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
pub(crate) fn event_params(cfg: &ConfigState, ctx: &Ctx, head: &ReqHead) -> HashMap<String, String> {
    let credentials = logger::request_info(ctx).cred.get();
    extract_req_params(&credentials, cfg.site.read().region(), head, ctx)
}

/// The facts of the connection a request arrived on (peer address, TLS state), as the server put them into the request
/// extensions; a request that did not come through the server loop (a test) has no peer and no TLS.
pub(crate) fn conn_of(extensions: &http::Extensions) -> ConnMeta {
    extensions.get::<ConnMeta>().cloned().unwrap_or_else(ConnMeta::detached)
}

/// The head of a request as the helpers read it: the neutral `x-s3lite-*` spellings reach them under the upstream names, the
/// peer address and the TLS state of its connection (`aws:SecureTransport` reads the latter) are the ones the server recorded.
pub(crate) fn head_of(method: &http::Method, uri: &http::Uri, headers: &http::HeaderMap, connection: &ConnMeta) -> ReqHead {
    let mut headers = headers.clone();
    xhttp::alias_request_headers(&mut headers);
    ReqHead::new(method, uri, &headers, &connection.remote, connection.tls.is_some()).with_source_trust(connection.source_trust.clone())
}

pub(crate) fn new_ctx(cfg: &ConfigState, rt: &RuntimeState, api: &str, target: (&str, &str), head: &ReqHead, id: Option<String>) -> Ctx {
    let info = logger::ReqInfo {
        deployment_id: rt.deployment_id(),
        site_region: cfg.site.read().region(),
        request_id: id.unwrap_or_else(|| must_get_request_id(utc_now())),
        remote_host: head.remote_addr.rsplit_once(':').map(|(host, _)| host.to_string()).unwrap_or_default(),
        host: head.host.clone(),
        user_agent: head.value("User-Agent"),
        api: api.to_string(),
        bucket_name: target.0.to_string().into(),
        object_name: target.1.to_string().into(),
        version_id: head.form().get_value("versionId").trim().to_string().into(),
        ..Default::default()
    };
    logger::set_req_info(&Ctx::background(), Arc::new(info))
}

#[cfg(test)]
mod tests;
