//! The `/api/v1` routes of the config family: the whole config, the key/value settings and their history.
use super::super::rest_kit::{self, routes::RouteTable};
use crate::cmd::admin_router::AdminAPIHandlers;
use s3lite_services::cmd::{AppState, api};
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
use ::http::Method;

/// A native route handler for a method of the admin handler set (the object layer is required).
macro_rules! n {
    ($app:expr, $api:expr, $name:ident, $name_label:literal) => {{
        let api = $api;
        rest_kit::native_checked($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let admin_api = AdminAPIHandlers::of(app);
    table.route(&[Method::GET], "/config").native(n!(app, admin_api, get_config_handler, "GetConfigHandler"));
    table.route(&[Method::PUT], "/config").native(n!(app, admin_api, set_config_handler, "SetConfigHandler"));
    table.route(&[Method::GET], "/config/kv").native(n!(app, admin_api, get_config_kv_handler, "GetConfigKVHandler")).queries(&["key", "{key:.*}"]);
    table.route(&[Method::PUT], "/config/kv").native(n!(app, admin_api, set_config_kv_handler, "SetConfigKVHandler"));
    table.route(&[Method::DELETE], "/config/kv").native(n!(app, admin_api, del_config_kv_handler, "DelConfigKVHandler"));
    table.route(&[Method::GET], "/config/help").native(n!(app, admin_api, help_config_kv_handler, "HelpConfigKVHandler")).queries(&["subSys", "{subSys:.*}", "key", "{key:.*}"]);
    table.route(&[Method::GET], "/config/history").native(n!(app, admin_api, list_config_history_kv_handler, "ListConfigHistoryKVHandler"));
    table.route(&[Method::PUT], "/config/history/{restoreId}").native(n!(app, admin_api, restore_config_history_kv_handler, "RestoreConfigHistoryKVHandler"));
    table.route(&[Method::DELETE], "/config/history/{restoreId}").native(n!(app, admin_api, clear_config_history_kv_handler, "ClearConfigHistoryKVHandler"));
}
