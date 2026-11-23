use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;
use crate::internal::handlers::proxy::source_req::SourceReq;
use crate::internal::handlers::proxy::ip_forwarded::get_source_ip_raw;

// GetSourceIP retrieves the IP from the request headers
// and falls back to r.RemoteAddr when necessary.
pub fn get_source_ip(source_request: &SourceReq<'_>) -> String {
    let address = get_source_ip_raw(source_request);
    if address.contains(':') {
        return format!("[{}]", address);
    }
    address
}
