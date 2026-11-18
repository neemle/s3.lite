//! The admin REST API under `/api/v1` (contract: spec node "Admin REST API /api/v1: path table"). One file per family; each
//! registers its routes on the table with native handlers (`rest_kit::native`). Errors are `{"error":"<message>"}`, bodies and
//! replies are plain JSON, authentication is SigV4 plus the IAM admin action check of the handler.
use super::rest_kit::{self, routes::RouteTable};

mod buckets;
mod config;
mod iam;
mod kms;
mod server;
mod site;
mod site_rpc;

pub use site_rpc::{SiteRpc, action_of, document, site_rpc_routes, status_of};

/// The path prefix of the API.
pub(crate) const API_V1_PREFIX: &str = "/api/v1";

/// The admin surface: the API routes and the site replication service; a path nobody serves answers the JSON 404.
pub fn admin_routes(app: &'static super::AppState) -> axum::Router {
    api_v1_routes(app).merge(site_rpc_routes(app))
}

/// The router of the API: the route tables of all families, traced and compressed.
fn api_v1_routes(app: &'static super::AppState) -> axum::Router {
    let mut table = RouteTable::new(API_V1_PREFIX);
    server::register(&mut table, app);
    config::register(&mut table, app);
    iam::register(&mut table, app);
    buckets::register(&mut table, app);
    kms::register(&mut table, app);
    site::register(&mut table, app);
    table.traced(rest_kit::TraceCfg { app, internode: false });
    table.into_router()
}
