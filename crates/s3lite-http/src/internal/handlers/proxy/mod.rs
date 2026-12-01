//! PORT OF go-src/internal/handlers/proxy.go (488 lines)

#![warn(unused_must_use)]

mod constants;
mod source_ip_trust;
mod source_trust;
mod remote_addr;
mod tls_info;
mod source_req;
mod ip_forwarded;
mod source_ip;

pub(crate) use constants::{
    FORWARDED, X_FORWARDED_HOST, X_FORWARDED_PORT, X_FORWARDED_PROTO,
    X_REAL_IP,
};
pub use constants::ENV_TRUSTED_PROXIES;
pub use source_ip_trust::SourceIPTrust;
pub use source_trust::SourceTrust;
pub use remote_addr::RemoteAddr;
pub use tls_info::TlsInfo;
pub use source_req::SourceReq;
pub(crate) use ip_forwarded::{
    has_tls, req_host,
};
pub use ip_forwarded::{
    canonical_source_ip, get_source_ip_raw, get_source_scheme, net_split_host_port,
    trusts_forwarded_headers,
};
pub use source_ip::get_source_ip;

#[cfg(test)]
mod proxy_tests;

