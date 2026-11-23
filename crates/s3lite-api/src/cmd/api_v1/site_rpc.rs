//! The surface of the site-to-site RPC of site replication (`s3lite-sitepb`): the service is mounted on the admin router, so
//! it shares the listener (HTTP/2 over TLS, or h2c on a plain listener) and the surface of the admin API; its paths start
//! with `s3lite_sitepb::SERVICE_PREFIX`. What a call does is the backend of `s3lite-services` (`site_rpc_backend`).
use s3lite_services::cmd::AppState;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
pub use s3lite_services::cmd::site_rpc_backend::{SiteRpc, action_of, status_of};

/// The router of the service: one wildcard route to the tonic routes (they answer the unknown methods themselves).
pub fn site_rpc_routes(app: &'static AppState) -> axum::Router {
    let path = format!("{}{{*method}}", s3lite_sitepb::SERVICE_PREFIX);
    axum::Router::new().route_service(&path, s3lite_sitepb::routes(SiteRpc { host: app.host_ports(), app }))
}
