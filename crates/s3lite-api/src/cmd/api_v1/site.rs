//! The `/api/v1` routes of the site family: the operator calls of site replication. The calls between the sites are the gRPC
//! service of `site_rpc`.
use super::super::rest_kit::{self, routes::RouteTable};
use super::super::*;
use ::http::Method;

/// A native route handler of the admin API handlers.
macro_rules! n {
    ($app:expr_2021, $api:expr_2021, $name:ident) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = adminAPIHandlers { app };
    table.route(&[Method::PUT], "/site-replication").native(n!(app, api, SiteReplicationAdd));
    table.route(&[Method::DELETE], "/site-replication").native(n!(app, api, SiteReplicationRemove));
    table.route(&[Method::GET], "/site-replication").native(n!(app, api, SiteReplicationInfo));
    table.route(&[Method::GET], "/site-replication/status").native(n!(app, api, SiteReplicationStatus));
    table.route(&[Method::PUT], "/site-replication/edit").native(n!(app, api, SiteReplicationEdit));
    table.route(&[Method::POST], "/site-replication/resync/{operation}").native(n!(app, api, SiteReplicationResyncOp));
}
