use crate::cmd::TeleState;
use crate::{
    load_api_requests_ttfb_metrics, load_bucket_apittfb_metrics,
};
use std::sync::Arc;
use s3lite_service_core::cmd::{
    AppState, BucketMetricsLoaderFn, MetricValues, MetricsCache, MetricsGroup,
    MetricsLoaderFn,
};
use crate::{
    API_REJECTED_AUTH_TOTAL_MD, API_REJECTED_HEADER_TOTAL_MD, API_REJECTED_INVALID_TOTAL_MD,
    API_REJECTED_TIMESTAMP_TOTAL_MD, API_REQUESTS4XX_ERRORS_TOTAL_MD,
    API_REQUESTS5XX_ERRORS_TOTAL_MD, API_REQUESTS_CANCELED_TOTAL_MD, API_REQUESTS_COLLECTOR_PATH,
    API_REQUESTS_ERRORS_TOTAL_MD, API_REQUESTS_INCOMING_TOTAL_MD, API_REQUESTS_IN_FLIGHT_TOTAL_MD,
    API_REQUESTS_TOTAL_MD, API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD,
    API_REQUESTS_WAITING_TOTAL_MD, API_TRAFFIC_RECV_BYTES_MD, API_TRAFFIC_SENT_BYTES_MD, BUCKET_API_COLLECTOR_PATH, BUCKET_API_REQUESTS4XX_ERRORS_MD,
    BUCKET_API_REQUESTS5XX_ERRORS_MD, BUCKET_API_REQUESTS_CANCELED_MD,
    BUCKET_API_REQUESTS_IN_FLIGHT_MD, BUCKET_API_REQUESTS_TOTAL_MD,
    BUCKET_API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD, BUCKET_API_TRAFFIC_RECV_BYTES_MD,
    BUCKET_API_TRAFFIC_SENT_BYTES_MD, BUCKET_REPLICATION_COLLECTOR_PATH,
    BUCKET_REPL_LAST_HR_FAILED_BYTES_MD, BUCKET_REPL_LAST_HR_FAILED_COUNT_MD,
    BUCKET_REPL_LAST_MIN_FAILED_BYTES_MD, BUCKET_REPL_LAST_MIN_FAILED_COUNT_MD,
    BUCKET_REPL_LATENCY_MS_MD, BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES_MD,
    BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL_MD,
    BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES_MD, BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL_MD,
    BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES_MD,
    BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL_MD,
    BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES_MD, BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL_MD,
    BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES_MD,
    BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL_MD, BUCKET_REPL_SENT_BYTES_MD,
    BUCKET_REPL_SENT_COUNT_MD, BUCKET_REPL_TOTAL_FAILED_BYTES_MD,
    BUCKET_REPL_TOTAL_FAILED_COUNT_MD, join_bucket_loaders, join_loaders,
    load_api_requests_http_metrics, load_api_requests_network_metrics,
    load_bucket_apihttp_metrics, load_bucket_replication_metrics, new_bucket_metrics_group, new_metrics_group,
};
use s3lite_ctx::Ctx;

pub(super) fn api_requests_group(app: &'static AppState) -> MetricsGroup {
    let tele: &'static TeleState = &app.tele;
    new_metrics_group(
        API_REQUESTS_COLLECTOR_PATH,
        vec![
            API_REJECTED_AUTH_TOTAL_MD.clone(),
            API_REJECTED_HEADER_TOTAL_MD.clone(),
            API_REJECTED_TIMESTAMP_TOTAL_MD.clone(),
            API_REJECTED_INVALID_TOTAL_MD.clone(),
            API_REQUESTS_WAITING_TOTAL_MD.clone(),
            API_REQUESTS_INCOMING_TOTAL_MD.clone(),
            API_REQUESTS_IN_FLIGHT_TOTAL_MD.clone(),
            API_REQUESTS_TOTAL_MD.clone(),
            API_REQUESTS_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS5XX_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS4XX_ERRORS_TOTAL_MD.clone(),
            API_REQUESTS_CANCELED_TOTAL_MD.clone(),
            API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD.clone(),
            API_TRAFFIC_SENT_BYTES_MD.clone(),
            API_TRAFFIC_RECV_BYTES_MD.clone(),
        ],
        join_loaders(vec![
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_api_requests_http_metrics(tele, ctx, metrics, cache)) as MetricsLoaderFn,
            Arc::new(load_api_requests_ttfb_metrics) as MetricsLoaderFn,
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache| load_api_requests_network_metrics(tele, ctx, metrics, cache)) as MetricsLoaderFn,
        ]),
    )
}

pub(super) fn bucket_api_group(app: &'static AppState) -> MetricsGroup {
    let tele: &'static TeleState = &app.tele;
    new_bucket_metrics_group(
        BUCKET_API_COLLECTOR_PATH,
        vec![
            BUCKET_API_TRAFFIC_RECV_BYTES_MD.clone(),
            BUCKET_API_TRAFFIC_SENT_BYTES_MD.clone(),
            BUCKET_API_REQUESTS_IN_FLIGHT_MD.clone(),
            BUCKET_API_REQUESTS_TOTAL_MD.clone(),
            BUCKET_API_REQUESTS_CANCELED_MD.clone(),
            BUCKET_API_REQUESTS4XX_ERRORS_MD.clone(),
            BUCKET_API_REQUESTS5XX_ERRORS_MD.clone(),
            BUCKET_API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD.clone(),
        ],
        join_bucket_loaders(vec![
            Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]| load_bucket_apihttp_metrics(tele, ctx, metrics, cache, buckets)) as BucketMetricsLoaderFn,
            Arc::new(load_bucket_apittfb_metrics) as BucketMetricsLoaderFn,
        ]),
    )
}

pub(super) fn bucket_replication_group(app: &'static AppState) -> MetricsGroup {
    new_bucket_metrics_group(
        BUCKET_REPLICATION_COLLECTOR_PATH,
        vec![
            BUCKET_REPL_LAST_HR_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_LAST_HR_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_LAST_MIN_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_LAST_MIN_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_LATENCY_MS_MD.clone(),
            BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES_MD.clone(),
            BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL_MD.clone(),
            BUCKET_REPL_SENT_BYTES_MD.clone(),
            BUCKET_REPL_SENT_COUNT_MD.clone(),
            BUCKET_REPL_TOTAL_FAILED_BYTES_MD.clone(),
            BUCKET_REPL_TOTAL_FAILED_COUNT_MD.clone(),
            BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES_MD.clone(),
        ],
        Arc::new(move |ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]| load_bucket_replication_metrics(app, ctx, metrics, cache, buckets)),
    )
}
