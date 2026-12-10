//! The front service: the s3s service and the tower stack around it (`stack`) behind the hyper-level hook of the server. It
//! answers every request that no surface (admin, STS, internode, health, metrics) claimed, so s3s owns the rest of the path
//! space: an unknown operation, a bad method or a reserved path is an S3 error document. The stack gives the requests the
//! cross-cutting behaviour (request id, headers, CORS, throttling, statistics, audit, panic recovery).
use crate::access::{IamAccess, IamAuth};
use crate::s3::Adapter;
use crate::s3conf::{self, Domains, StrictNames};
use crate::stack::{self, Stack};
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use s3lite_http::internal::http::{FrontBody, FrontService};
use s3lite_services::cmd::AppState;
use s3s::service::{S3Service, S3ServiceBuilder};
use tower::ServiceExt;

pub(crate) struct S3Front {
    stack: Stack,
}

impl S3Front {
    pub(crate) fn new(state: &'static AppState) -> S3Front {
        S3Front { stack: request_service(state) }
    }
}

/// Builds the S3 request service for callers that already have an HTTP request body.
pub fn request_service(state: &'static AppState) -> Stack {
    stack::build(state, service(state))
}

/// The s3s service: our credential lookup and authorization, the settings of the server, the bucket-name rules and the
/// virtual-host domains of the deployment.
pub(crate) fn service(state: &'static AppState) -> S3Service {
    let mut builder = S3ServiceBuilder::new(Adapter);
    builder.set_auth(IamAuth { state });
    builder.set_access(IamAccess { state });
    builder.set_config(s3conf::config());
    builder.set_validation(StrictNames);
    let node = &state.host_ports().node;
    if let Some(hosts) = Domains::for_volume(&node.domain_names(), node.sys_dirs().reserved_bucket()) {
        builder.set_host(hosts);
    }
    builder.build()
}

type Incoming = hyper::Request<hyper::body::Incoming>;

impl FrontService for S3Front {
    fn serve(&self, request: Incoming) -> BoxFuture<'static, hyper::Response<FrontBody>> {
        let stack = self.stack.clone();
        Box::pin(async move {
            let resp = match stack.oneshot(request.map(axum::body::Body::new)).await {
                Ok(resp) => resp,
                Err(never) => match never {},
            };
            let (head, body) = resp.into_parts();
            hyper::Response::from_parts(head, body.map_err(std::io::Error::other).boxed_unsync())
        })
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod checksum_tests;

#[cfg(test)]
mod write_tests;
