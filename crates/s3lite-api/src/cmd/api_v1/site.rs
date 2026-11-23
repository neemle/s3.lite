//! The `/api/v1` routes of the site family: the operator calls of site replication. The calls between the sites are the gRPC
//! service of `site_rpc`.
use super::super::rest_kit::{self, routes::RouteTable};
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_services::cmd::AppState;
use base64::Engine as _;
use ::http::Method;

/// A native route handler of the admin API handlers.
macro_rules! n {
    ($app:expr_2021, $api:expr_2021, $name:ident, $name_label:literal) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = AdminAPIHandlers::of(app);
    table.route(&[Method::PUT], "/site-replication").native(n!(app, api, site_replication_add, "SiteReplicationAdd"));
    table.route(&[Method::DELETE], "/site-replication").native(n!(app, api, site_replication_remove, "SiteReplicationRemove"));
    table.route(&[Method::GET], "/site-replication").native(n!(app, api, site_replication_info, "SiteReplicationInfo"));
    table.route(&[Method::GET], "/site-replication/status").native(n!(app, api, site_replication_status, "SiteReplicationStatus"));
    table.route(&[Method::PUT], "/site-replication/edit").native(n!(app, api, site_replication_edit, "SiteReplicationEdit"));
    table.route(&[Method::POST], "/site-replication/resync/{operation}").native(n!(app, api, site_replication_resync_op, "SiteReplicationResyncOp"));
}
