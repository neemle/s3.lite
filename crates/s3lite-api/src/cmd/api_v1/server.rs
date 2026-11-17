//! The `/api/v1` routes of the server family: server and cluster information, service control, update, heal, profiling, locks,
//! speed tests, trace and log.
use super::super::rest_kit::{native, native_checked, routes::RouteTable};
use super::super::*;
use ::http::Method;
use std::sync::atomic::Ordering::SeqCst;

// A handler that needs the object layer answers ServerNotInitialized while there is none; `open` ones check it themselves.
macro_rules! checked {
    ($app:expr_2021, $api:expr_2021, $name:ident) => {{
        let api = $api;
        native_checked($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}
macro_rules! open {
    ($app:expr_2021, $api:expr_2021, $name:ident) => {{
        let api = $api;
        native($app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = adminAPIHandlers { app };
    register_info(table, app, api);
    register_diagnostics(table, app, api);
}

/// Information, service control, update and heal.
fn register_info(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::GET], "/info").native(open!(app, api, ServerInfoHandler));
    table.route(&[Method::GET], "/storage").native(checked!(app, api, StorageInfoHandler));
    table.route(&[Method::GET], "/usage").native(checked!(app, api, DataUsageInfoHandler));
    table.route(&[Method::GET], "/metrics").native(checked!(app, api, MetricsHandler)).no_compress();
    table.route(&[Method::GET], "/health-info").native(checked!(app, api, HealthInfoHandler)).no_compress();
    table.route(&[Method::POST], "/service/{action}").native(checked!(app, api, ServiceV2Handler));
    table.route(&[Method::POST], "/update").native(checked!(app, api, ServerUpdateV2Handler));

    if app.rt.is_dist_erasure.load(SeqCst) || app.rt.is_erasure.load(SeqCst) {
        table.route(&[Method::POST], "/heal").native(checked!(app, api, HealHandler)).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}").native(checked!(app, api, HealHandler)).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}/{prefix:.*}").native(checked!(app, api, HealHandler)).no_compress();
        table.route(&[Method::GET], "/heal-status").native(checked!(app, api, BackgroundHealStatusHandler));
    }
}

/// Profiling, locks, speed tests, trace and log.
fn register_diagnostics(table: &mut RouteTable, app: &'static AppState, api: adminAPIHandlers) {
    table.route(&[Method::POST], "/profiling").native(open!(app, api, StartProfilingHandler)).queries(&["profilerType", "{profilerType:.*}"]);
    table.route(&[Method::GET], "/profiling").native(open!(app, api, DownloadProfilingHandler)).no_compress();
    table.route(&[Method::POST], "/profile").native(open!(app, api, ProfileHandler)).no_compress();

    if app.rt.is_dist_erasure.load(SeqCst) {
        table.route(&[Method::GET], "/locks").native(checked!(app, api, TopLocksHandler)).no_compress();
        table.route(&[Method::DELETE], "/locks").native(checked!(app, api, ForceUnlockHandler)).queries(&["paths", "{paths:.*}"]);
    }

    table.route(&[Method::POST], "/speedtest/object").native(checked!(app, api, ObjectSpeedTestHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/drive").native(checked!(app, api, DriveSpeedtestHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/net").native(checked!(app, api, NetperfHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/site").native(checked!(app, api, SitePerfHandler)).no_compress();
    table.route(&[Method::GET], "/trace").native(open!(app, api, TraceHandler)).no_compress();
    table.route(&[Method::GET], "/log").native(checked!(app, api, ConsoleLogHandler)).no_compress();
}
