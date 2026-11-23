use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_kernel::pkg::env;
use std::sync::Arc;

/// The facts of a request the source-address helpers read.
pub(super) struct Req {
    pub(super) headers: http::HeaderMap,
    pub(super) remote: String,
    /// The policy of the environment at the time the request was made.
    pub(super) trust: handlers::SourceTrust,
}

impl Req {
pub(super) fn view(&self) -> handlers::SourceReq<'_> {
        handlers::SourceReq { headers: &self.headers, remote: &self.remote, tls: false, host: "", trust: &self.trust }
    }
}
