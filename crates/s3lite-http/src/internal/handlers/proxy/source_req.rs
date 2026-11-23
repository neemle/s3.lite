use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;
use crate::internal::handlers::proxy::source_trust::SourceTrust;

/// What the source-address helpers need to know about a request: its headers, the peer address ("ip:port"), whether the
/// connection is TLS, and the host the request was addressed to when it carries no Host header (HTTP/2's :authority).
#[derive(Clone, Copy)]
pub struct SourceReq<'a> {
    pub headers: &'a http::HeaderMap,
    pub remote: &'a str,
    pub tls: bool,
    pub host: &'a str,
    /// Which peers may tell the server where the request came from.
    pub trust: &'a SourceTrust,
}
