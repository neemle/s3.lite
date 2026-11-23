use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::anyhow;
use crate::cmd::host;
use crate::cmd::hub_ports::{NotificationRules, PoolDecommissionControl, RemoteTargetAdministration};
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataStore;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::roundtrip::RoundTripper;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_types::cmd::endpoint;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::reloc::api_errors::APIError;
use bytes::Bytes;
use crate::cmd::ProxiedReply;
use crate::cmd::ProxyCtx;
use s3lite_types::cmd::ProxyEndpoint;
use crate::cmd::ReqHead;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::cmd::encode_response;
use crate::cmd::get_api_error_response;
use s3lite_types::reloc::api_errors::http_status;
use crate::cmd::proxy_log_if;
use crate::cmd::set_common_headers;
use crate::cmd::to_api_error;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;
use crate::internal::logger;
use s3lite_kernel::domain::kernel::net as xnet;


// Returns "/bucketName/objectName" for path-style or virtual-host-style requests.
pub fn get_resource(path: &str, host: &str, domains: &[String]) -> Result<String> {
    if domains.is_empty() {
        return Ok(path.to_string());
    }

    // If virtual-host-style is enabled construct the "resource" properly.
    let xhost = xnet::parse_host(host)?;

    for domain in domains {
        if xhost.name == SYS_RESERVED_BUCKET.to_string() + "." + domain {
            continue;
        }
        if !xhost.name.ends_with(&(".".to_string() + domain)) {
            continue;
        }
        let bucket = xhost.name.strip_suffix(&(".".to_string() + domain)).unwrap_or(&xhost.name);
        return Ok(SLASH_SEPARATOR.to_string() + &path_join(&[bucket, path]));
    }
    Ok(path.to_string())
}






// proxyHttpRequest is the request the transport sends to the endpoint: the method, target, headers and body of the request
// of the head (the Host header is passed on when the request was addressed to another host).
fn proxy_http_request(head: &ReqHead, scheme: &str, endpoint: &ProxyEndpoint, body: &Bytes) -> Result<::http::Request<Bytes>> {
    let mut b = ::http::Request::builder().method(head.method.clone()).uri(format!("{scheme}://{}{}", endpoint.host, head.target));
    for (name, value) in &head.headers {
        b = b.header(name, value);
    }
    if !head.host.is_empty() && head.host != endpoint.host {
        b = b.header(::http::header::HOST, head.host.as_str());
    }
    if !body.is_empty() && !head.headers.contains_key(::http::header::CONTENT_LENGTH) {
        b = b.header(::http::header::CONTENT_LENGTH, body.len());
    }
    Ok(b.body(body.clone())?)
}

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
