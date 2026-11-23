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
    ENV_XFF_HEADER, FORWARDED, FOR_REGEX, MAX_FORWARDED_HOPS, PROTO_REGEX, TRUST_NO_PROXIES,
    X_FORWARDED_FOR, X_FORWARDED_HOST, X_FORWARDED_PORT, X_FORWARDED_PROTO, X_FORWARDED_SCHEME,
    X_REAL_IP,
};
pub use constants::ENV_TRUSTED_PROXIES;
pub use source_ip_trust::SourceIPTrust;
pub use source_trust::SourceTrust;
pub use remote_addr::RemoteAddr;
pub use tls_info::TlsInfo;
pub use source_req::SourceReq;
pub(crate) use ip_forwarded::{
    forwarded_for_addr, get_source_ip_from_headers, has_tls, hdr_get, hdr_values, ip_string,
    last_value, net_parse_ip, remote_addr, req_host,
};
pub use ip_forwarded::{
    canonical_source_ip, get_source_ip_raw, get_source_scheme, net_split_host_port,
    trusts_forwarded_headers,
};
pub use source_ip::get_source_ip;

use ip_forwarded::{first_forwarded_for, real_ip_or_forwarded};
