//! Items that the Go package keeps in handler files (`api_router`, `common_main`, `server_main`, the per-bucket-config
//! handlers, ...) but that the services need: relocated here so the services never depend on the inbound crate.

#![warn(unused_must_use)]

mod constants;
mod zip_out;
mod proxy_request;
mod zip_in;
mod proxy_ctx;
mod proxied_reply;
mod proxied;
mod server_properties;

#[cfg(test)]
mod relay_tests;

pub use constants::STS_REQUEST_BODY_LIMIT;
pub use zip_out::ZipOut;
pub use proxy_request::{
    prepare_multipart_checksum_reader, proxy_request_by_node_index, proxy_request_by_token,
    set_http_server,
};
pub use zip_in::ZipIn;
pub use proxy_ctx::ProxyCtx;
pub use proxied_reply::ProxiedReply;
pub use proxied::Proxied;
pub use server_properties::ServerProperties;
pub use s3lite_types::reloc::misc::get_url_scheme;


use crate::cmd::{
    RealtimeMetrics, SRMetricsSummary,
};

// Grid payload codecs of the service types (the transport crate owns `RoundTripper` but must not name these types).
s3lite_grid::impl_round_tripper_msgp!(
    SRMetricsSummary,
);

// realtimeMetrics is not ported to a Go-compatible msgp codec yet: rmp-serde named maps (fine between Rust nodes;
// the admin `metrics` stream and getMetricsRPC carry it as JSON, see tests/golden_peer_vectors.rs).
s3lite_grid::impl_round_tripper_serde!(RealtimeMetrics);
