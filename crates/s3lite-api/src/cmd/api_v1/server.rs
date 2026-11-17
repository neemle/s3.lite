//! The `/api/v1` routes of the server family: server and cluster information, service control, update, heal, profiling, locks,
//! speed tests, trace and log.
use super::super::rest_kit::{native, native_checked, routes::RouteTable};
use super::super::*;
use ::http::Method;
use std::sync::atomic::Ordering::SeqCst;

/// Registers the routes of the family.
pub fn register(table: &mut RouteTable, app: &'static AppState) {
    let api = adminAPIHandlers { app };
    // A handler that needs the object layer answers ServerNotInitialized while there is none; `open` ones check it themselves.
    macro_rules! checked {
        ($name:ident) => {
            native_checked(app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
        };
    }
    macro_rules! open {
        ($name:ident) => {
            native(app, concat!("adminAPIHandlers.", stringify!($name)), move |c| Box::pin(async move { api.$name(c).await }))
        };
    }

    table.route(&[Method::GET], "/info").native(open!(ServerInfoHandler));
    table.route(&[Method::GET], "/storage").native(checked!(StorageInfoHandler));
    table.route(&[Method::GET], "/usage").native(checked!(DataUsageInfoHandler));
    table.route(&[Method::GET], "/metrics").native(checked!(MetricsHandler)).no_compress();
    table.route(&[Method::GET], "/health-info").native(checked!(HealthInfoHandler)).no_compress();
    table.route(&[Method::POST], "/service/{action}").native(checked!(ServiceV2Handler));
    table.route(&[Method::POST], "/update").native(checked!(ServerUpdateV2Handler));

    if app.rt.is_dist_erasure.load(SeqCst) || app.rt.is_erasure.load(SeqCst) {
        table.route(&[Method::POST], "/heal").native(checked!(HealHandler)).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}").native(checked!(HealHandler)).no_compress();
        table.route(&[Method::POST], "/heal/{bucket}/{prefix:.*}").native(checked!(HealHandler)).no_compress();
        table.route(&[Method::GET], "/heal-status").native(checked!(BackgroundHealStatusHandler));
    }

    table.route(&[Method::POST], "/profiling").native(open!(StartProfilingHandler)).queries(&["profilerType", "{profilerType:.*}"]);
    table.route(&[Method::GET], "/profiling").native(open!(DownloadProfilingHandler)).no_compress();
    table.route(&[Method::POST], "/profile").native(open!(ProfileHandler)).no_compress();

    if app.rt.is_dist_erasure.load(SeqCst) {
        table.route(&[Method::GET], "/locks").native(checked!(TopLocksHandler)).no_compress();
        table.route(&[Method::DELETE], "/locks").native(checked!(ForceUnlockHandler)).queries(&["paths", "{paths:.*}"]);
    }

    table.route(&[Method::POST], "/speedtest/object").native(checked!(ObjectSpeedTestHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/drive").native(checked!(DriveSpeedtestHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/net").native(checked!(NetperfHandler)).no_compress();
    table.route(&[Method::POST], "/speedtest/site").native(checked!(SitePerfHandler)).no_compress();
    table.route(&[Method::GET], "/trace").native(open!(TraceHandler)).no_compress();
    table.route(&[Method::GET], "/log").native(checked!(ConsoleLogHandler)).no_compress();
}
