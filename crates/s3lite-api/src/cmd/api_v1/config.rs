//! The `/api/v1` routes of the config family: the whole config, the key/value settings and their history.
use super::super::rest_kit::{self, routes::RouteTable};
use super::super::*;
use ::http::Method;

/// A native route handler for a method of the admin handler set (the object layer is required).
macro_rules! n {
    ($app:expr, $api:expr, $name:ident) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let adminAPI = adminAPIHandlers { app };
    table.route(&[Method::GET], "/config").native(n!(app, adminAPI, GetConfigHandler));
    table.route(&[Method::PUT], "/config").native(n!(app, adminAPI, SetConfigHandler));
    table.route(&[Method::GET], "/config/kv").native(n!(app, adminAPI, GetConfigKVHandler)).queries(&["key", "{key:.*}"]);
    table.route(&[Method::PUT], "/config/kv").native(n!(app, adminAPI, SetConfigKVHandler));
    table.route(&[Method::DELETE], "/config/kv").native(n!(app, adminAPI, DelConfigKVHandler));
    table.route(&[Method::GET], "/config/help").native(n!(app, adminAPI, HelpConfigKVHandler)).queries(&["subSys", "{subSys:.*}", "key", "{key:.*}"]);
    table.route(&[Method::GET], "/config/history").native(n!(app, adminAPI, ListConfigHistoryKVHandler));
    table.route(&[Method::PUT], "/config/history/{restoreId}").native(n!(app, adminAPI, RestoreConfigHistoryKVHandler));
    table.route(&[Method::DELETE], "/config/history/{restoreId}").native(n!(app, adminAPI, ClearConfigHistoryKVHandler));
}
