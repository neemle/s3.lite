//! The `/api/v1` routes of the kms family: the KMS API (status, metrics, APIs, version and the key calls).
use super::super::rest_kit::{self, routes::RouteTable};
use crate::cmd::kms_handlers::KmsAPIHandlers;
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

/// A native route handler for a method of the KMS handler set.
macro_rules! n {
    ($app:expr, $api:expr, $name:ident, $name_label:literal) => {{
        let api = $api;
        rest_kit::native($app, concat!("kmsAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let kms_api = KmsAPIHandlers::of(app);
    table.route(&[Method::GET], "/kms/status").native(n!(app, kms_api, kms_status_handler, "KMSStatusHandler"));
    table.route(&[Method::GET], "/kms/metrics").native(n!(app, kms_api, kms_metrics_handler, "KMSMetricsHandler"));
    table.route(&[Method::GET], "/kms/apis").native(n!(app, kms_api, kmsap_is_handler, "KMSAPIsHandler"));
    table.route(&[Method::GET], "/kms/version").native(n!(app, kms_api, kms_version_handler, "KMSVersionHandler"));
    table.route(&[Method::GET], "/kms/keys").native(n!(app, kms_api, kms_list_keys_handler, "KMSListKeysHandler"));
    table.route(&[Method::POST], "/kms/keys/{key-id}").native(n!(app, kms_api, kms_create_key_handler, "KMSCreateKeyHandler"));
    table.route(&[Method::GET], "/kms/keys/{key-id}/status").native(n!(app, kms_api, kms_key_status_handler, "KMSKeyStatusHandler"));
}
