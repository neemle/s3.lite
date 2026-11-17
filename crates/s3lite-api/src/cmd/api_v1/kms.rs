//! The `/api/v1` routes of the kms family: the KMS API (status, metrics, APIs, version and the key calls).
use super::super::rest_kit::{self, routes::RouteTable};
use super::super::*;
use ::http::Method;

/// A native route handler for a method of the KMS handler set.
macro_rules! n {
    ($app:expr, $api:expr, $name:ident) => {{
        let api = $api;
        rest_kit::native($app, concat!("kmsAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let kmsAPI = kmsAPIHandlers { app };
    table.route(&[Method::GET], "/kms/status").native(n!(app, kmsAPI, KMSStatusHandler));
    table.route(&[Method::GET], "/kms/metrics").native(n!(app, kmsAPI, KMSMetricsHandler));
    table.route(&[Method::GET], "/kms/apis").native(n!(app, kmsAPI, KMSAPIsHandler));
    table.route(&[Method::GET], "/kms/version").native(n!(app, kmsAPI, KMSVersionHandler));
    table.route(&[Method::GET], "/kms/keys").native(n!(app, kmsAPI, KMSListKeysHandler));
    table.route(&[Method::POST], "/kms/keys/{key-id}").native(n!(app, kmsAPI, KMSCreateKeyHandler));
    table.route(&[Method::GET], "/kms/keys/{key-id}/status").native(n!(app, kmsAPI, KMSKeyStatusHandler));
}
