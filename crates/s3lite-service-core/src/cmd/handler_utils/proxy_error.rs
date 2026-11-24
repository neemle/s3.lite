use crate::cmd::*;
use crate::internal::http as xhttp;
use crate::cmd::{
    ProxiedReply, ProxyCtx, ReqHead, encode_response, get_api_error_response, proxy_log_if, set_common_headers, to_api_error,
};
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_types::reloc::api_errors::{APIError, http_status};
use bytes::Bytes;
use s3lite_types::cmd::ProxyEndpoint;
use crate::cmd::handler_utils::extract_metadata::proxy_http_request;

// The error of a failed proxying, as the XML error document of the API (the reply of the node that could not reach the other).
fn proxy_error_reply(ctx: &Ctx, error: APIError, req_path: &str) -> ProxiedReply {
    let status = if (100..1000).contains(&error.http_status_code) { error.http_status_code } else { http_status(::http::StatusCode::INTERNAL_SERVER_ERROR) };
    let mut headers = ::http::HeaderMap::new();
    if status == http_status(::http::StatusCode::SERVICE_UNAVAILABLE) || status == http_status(::http::StatusCode::TOO_MANY_REQUESTS) {
        xhttp::hdr::set(&mut headers, xhttp::RETRY_AFTER, "60");
    }
    let body = encode_response(&get_api_error_response(ctx, error, req_path, "", ""));
    set_common_headers(&mut headers, &logger::get_req_info(ctx).map(|info| info.site_region.clone()).unwrap_or_default());
    xhttp::hdr::set(&mut headers, xhttp::CONTENT_TYPE, "application/xml");
    xhttp::hdr::set(&mut headers, xhttp::CONTENT_LENGTH, &body.len().to_string());
    ProxiedReply { status, headers, body }
}

// Proxy any request to an endpoint: whether it worked, and the reply of the other node (with `returnErr` the error of a
// failed proxying is a reply as well).
pub async fn proxy_request(pc: &ProxyCtx<'_>, head: &ReqHead, body: &Bytes, endpoint: ProxyEndpoint, return_err: bool) -> (bool, Option<ProxiedReply>) {
    let ctx = pc.ctx;
    let scheme = if pc.rt.node.is_tls() { "https" } else { "http" };
    // handlers::Forwarder (reqwest/http-crate based) is not used: the reverse proxy (PassHost: true, ErrorHandler below)
    // is done directly over ep.Transport.
    let transport = endpoint.transport.clone().unwrap_or_else(|| xhttp::DEFAULT_TRANSPORT.clone());
    let sent = match proxy_http_request(head, scheme, &endpoint, body) {
        Ok(out_req) => transport.round_trip(out_req).await,
        Err(error) => Err(error),
    };
    match sent {
        Ok(response) => {
            let (parts, body) = response.into_parts();
            (true, Some(ProxiedReply { status: i32::from(parts.status.as_u16()), headers: parts.headers, body: body.to_vec() }))
        }
        Err(error) => {
            if !s3lite_ctx::is_canceled(&error) {
                proxy_log_if(&GLOBAL_CONTEXT, &error, &[]);
            }
            let reply = return_err.then(|| proxy_error_reply(ctx, to_api_error(ctx, &error), &head.url.path));
            (false, reply)
        }
    }
}

#[cfg(test)]
#[path = "proxy_error_tests.rs"]
mod proxy_error_tests;
