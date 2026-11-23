//! The surface of the site-to-site RPC of site replication (`s3lite-sitepb`): the service is mounted on the admin router, so
//! it shares the listener (HTTP/2 over TLS, or h2c on a plain listener) and the surface of the admin API; its paths start
//! with `s3lite_sitepb::SERVICE_PREFIX`. What a call does is the backend of `s3lite-services` (`site_rpc_backend`).
use s3lite_services::cmd::AppState;
use base64::Engine as _;
pub use s3lite_services::cmd::site_rpc_backend::{SiteRpc, action_of, status_of};

/// The router of the service: one wildcard route to the tonic routes (they answer the unknown methods themselves).
pub fn site_rpc_routes(app: &'static AppState) -> axum::Router {
    let path = format!("{}{{*method}}", s3lite_sitepb::SERVICE_PREFIX);
    axum::Router::new().route_service(&path, s3lite_sitepb::routes(SiteRpc { host: app.host_ports(), app }))
}
