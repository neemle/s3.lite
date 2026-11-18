//! The `/api/v1` routes of the server family: server and cluster information, service control, update, heal, profiling, locks,
//! speed tests, trace and log.
use super::super::rest_kit::{native, native_checked, routes::RouteTable};
use super::super::*;
use ::http::Method;
use std::sync::atomic::Ordering::SeqCst;

// A handler that needs the object layer answers ServerNotInitialized while there is none; `open` ones check it themselves.
macro_rules! checked {
    ($app:expr_2021, $api:expr_2021, $name:ident, $name_label:literal) => {{
        let api = $api;
        native_checked($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}
macro_rules! open {
    ($app:expr_2021, $api:expr_2021, $name:ident, $name_label:literal) => {{
        let api = $api;
        native($app, concat!("adminAPIHandlers.", $name_label), move |call| Box::pin(async move { api.$name(call).await }))
    }};
}

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = AdminAPIHandlers { app };
    register_info(table, app, api);
    register_diagnostics(table, app, api);
}

/// Information, service control, update and heal.
fn register_info(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::GET], "/info").native(open!(app, api, server_info_handler, "ServerInfoHandler"));
    table.route(&[Method::GET], "/storage").native(checked!(app, api, storage_info_handler, "StorageInfoHandler"));
    table.route(&[Method::GET], "/usage").native(checked!(app, api, data_usage_info_handler, "DataUsageInfoHandler"));
    table.route(&[Method::GET], "/metrics").native(checked!(app, api, metrics_handler, "MetricsHandler")).no_compress();
    table.route(&[Method::GET], "/health-info").native(checked!(app, api, health_info_handler, "HealthInfoHandler")).no_compress();
    table.route(&[Method::POST], "/service/{action}").native(checked!(app, api, service_v2_handler, "ServiceV2Handler"));
    table.route(&[Method::POST], "/update").native(checked!(app, api, server_update_v2_handler, "ServerUpdateV2Handler"));

    if app.rt.is_dist_erasure.load(SeqCst) || app.rt.is_erasure.load(SeqCst) {
        table.route(&[Method::POST], "/heal").native(checked!(app, api, heal_handler, "HealHandler")).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}").native(checked!(app, api, heal_handler, "HealHandler")).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}/{prefix:.*}").native(checked!(app, api, heal_handler, "HealHandler")).no_compress();
        table.route(&[Method::GET], "/heal-status").native(checked!(app, api, background_heal_status_handler, "BackgroundHealStatusHandler"));
    }
}

/// Profiling, locks, speed tests, trace and log.
fn register_diagnostics(table: &mut RouteTable, app: &'static AppState, api: AdminAPIHandlers) {
    table.route(&[Method::POST], "/profiling").native(open!(app, api, start_profiling_handler, "StartProfilingHandler")).queries(&["profilerType", "{profilerType:.*}"]);
    table.route(&[Method::GET], "/profiling").native(open!(app, api, download_profiling_handler, "DownloadProfilingHandler")).no_compress();
    table.route(&[Method::POST], "/profile").native(open!(app, api, profile_handler, "ProfileHandler")).no_compress();

    if app.rt.is_dist_erasure.load(SeqCst) {
        table.route(&[Method::GET], "/locks").native(checked!(app, api, top_locks_handler, "TopLocksHandler")).no_compress();
        table.route(&[Method::DELETE], "/locks").native(checked!(app, api, force_unlock_handler, "ForceUnlockHandler")).queries(&["paths", "{paths:.*}"]);
    }

    table.route(&[Method::POST], "/speedtest/object").native(checked!(app, api, object_speed_test_handler, "ObjectSpeedTestHandler")).no_compress();
    table.route(&[Method::POST], "/speedtest/drive").native(checked!(app, api, drive_speedtest_handler, "DriveSpeedtestHandler")).no_compress();
    table.route(&[Method::POST], "/speedtest/net").native(checked!(app, api, netperf_handler, "NetperfHandler")).no_compress();
    table.route(&[Method::POST], "/speedtest/site").native(checked!(app, api, site_perf_handler, "SitePerfHandler")).no_compress();
    table.route(&[Method::GET], "/trace").native(open!(app, api, trace_handler, "TraceHandler")).no_compress();
    table.route(&[Method::GET], "/log").native(checked!(app, api, console_log_handler, "ConsoleLogHandler")).no_compress();
}
