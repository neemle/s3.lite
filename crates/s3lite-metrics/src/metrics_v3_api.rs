//! PORT OF go-src/cmd/metrics-v3-api.go (224 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::{http_stats, metrics};
use s3lite_service_core::cmd::{BucketMetadataStore, api, buckets, tele};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::cmd::BUCKET_HTTP_REQUESTS_DURATION;
use s3lite_service_core::cmd::HTTP_REQUESTS_DURATION;
use std::collections::HashMap;
use s3lite_service_core::cmd::HistogramSelection;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use crate::new_counter_md;
use crate::new_gauge_md;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use std::sync::LazyLock;

pub(crate) const API_REJECTED_AUTH_TOTAL: MetricName = Cow::Borrowed("rejected_auth_total");
pub(crate) const API_REJECTED_HEADER_TOTAL: MetricName = Cow::Borrowed("rejected_header_total");
pub(crate) const API_REJECTED_TIMESTAMP_TOTAL: MetricName = Cow::Borrowed("rejected_timestamp_total");
pub(crate) const API_REJECTED_INVALID_TOTAL: MetricName = Cow::Borrowed("rejected_invalid_total");

pub(crate) const API_REQUESTS_WAITING_TOTAL: MetricName = Cow::Borrowed("waiting_total");
pub(crate) const API_REQUESTS_INCOMING_TOTAL: MetricName = Cow::Borrowed("incoming_total");

pub(crate) const API_REQUESTS_IN_FLIGHT_TOTAL: MetricName = Cow::Borrowed("inflight_total");
pub(crate) const API_REQUESTS_TOTAL: MetricName = Cow::Borrowed("total");
pub(crate) const API_REQUESTS_ERRORS_TOTAL: MetricName = Cow::Borrowed("errors_total");
pub(crate) const API_REQUESTS5XX_ERRORS_TOTAL: MetricName = Cow::Borrowed("5xx_errors_total");
pub(crate) const API_REQUESTS4XX_ERRORS_TOTAL: MetricName = Cow::Borrowed("4xx_errors_total");
pub(crate) const API_REQUESTS_CANCELED_TOTAL: MetricName = Cow::Borrowed("canceled_total");

pub(crate) const API_REQUESTS_TTFB_SECONDS_DISTRIBUTION: MetricName = Cow::Borrowed("ttfb_seconds_distribution");

pub(crate) const API_TRAFFIC_SENT_BYTES: MetricName = Cow::Borrowed("traffic_sent_bytes");
pub(crate) const API_TRAFFIC_RECV_BYTES: MetricName = Cow::Borrowed("traffic_received_bytes");

pub(crate) static API_REJECTED_AUTH_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REJECTED_AUTH_TOTAL,
    "Total number of requests rejected for auth failure", &["type"]));
pub(crate) static API_REJECTED_HEADER_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REJECTED_HEADER_TOTAL,
    "Total number of requests rejected for invalid header", &["type"]));
pub(crate) static API_REJECTED_TIMESTAMP_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REJECTED_TIMESTAMP_TOTAL,
    "Total number of requests rejected for invalid timestamp", &["type"]));
pub(crate) static API_REJECTED_INVALID_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REJECTED_INVALID_TOTAL,
    "Total number of invalid requests", &["type"]));

pub(crate) static API_REQUESTS_WAITING_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(API_REQUESTS_WAITING_TOTAL,
    "Total number of requests in the waiting queue", &["type"]));
pub(crate) static API_REQUESTS_INCOMING_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(API_REQUESTS_INCOMING_TOTAL,
    "Total number of incoming requests", &["type"]));

pub(crate) static API_REQUESTS_IN_FLIGHT_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(API_REQUESTS_IN_FLIGHT_TOTAL,
    "Total number of requests currently in flight", &["name", "type"]));
pub(crate) static API_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_TOTAL,
    "Total number of requests", &["name", "type"]));
pub(crate) static API_REQUESTS_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_ERRORS_TOTAL,
    "Total number of requests with (4xx and 5xx) errors", &["name", "type"]));
pub(crate) static API_REQUESTS5XX_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS5XX_ERRORS_TOTAL,
    "Total number of requests with 5xx errors", &["name", "type"]));
pub(crate) static API_REQUESTS4XX_ERRORS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS4XX_ERRORS_TOTAL,
    "Total number of requests with 4xx errors", &["name", "type"]));
pub(crate) static API_REQUESTS_CANCELED_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_CANCELED_TOTAL,
    "Total number of requests canceled by the client", &["name", "type"]));

pub(crate) static API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_TTFB_SECONDS_DISTRIBUTION,
    "Distribution of time to first byte across API calls", &["name", "type", "le"]));

pub(crate) static API_TRAFFIC_SENT_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_TRAFFIC_SENT_BYTES,
    "Total number of bytes sent", &["type"]));
pub(crate) static API_TRAFFIC_RECV_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_TRAFFIC_RECV_BYTES,
    "Total number of bytes received", &["type"]));

// loadAPIRequestsHTTPMetrics - reads S3 HTTP metrics.
//
// This is a `MetricsLoaderFn`.
//
// This includes node level S3 HTTP metrics.
//
// This function currently ignores `opts`.
pub(crate) fn load_api_requests_http_metrics(tele: &'static TeleState, _ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    // Collect node level S3 HTTP metrics.
    let http_stats = tele.http_stats.to_server_http_stats(false);

    // Currently we only collect S3 API related stats, so we set the "type"
    // label to "s3".

    metrics.set(API_REJECTED_AUTH_TOTAL, http_stats.total_s3_rejected_auth as f64, &["type", "s3"]);
    metrics.set(API_REJECTED_TIMESTAMP_TOTAL, http_stats.total_s3_rejected_time as f64, &["type", "s3"]);
    metrics.set(API_REJECTED_HEADER_TOTAL, http_stats.total_s3_rejected_header as f64, &["type", "s3"]);
    metrics.set(API_REJECTED_INVALID_TOTAL, http_stats.total_s3_rejected_invalid as f64, &["type", "s3"]);
    metrics.set(API_REQUESTS_WAITING_TOTAL, http_stats.s3_requests_in_queue as f64, &["type", "s3"]);
    metrics.set(API_REQUESTS_INCOMING_TOTAL, http_stats.s3_requests_incoming as f64, &["type", "s3"]);

    for (name, value) in http_stats.current_s3_requests.api_stats.iter() {
        metrics.set(API_REQUESTS_IN_FLIGHT_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in http_stats.total_s3_requests.api_stats.iter() {
        metrics.set(API_REQUESTS_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in http_stats.total_s3_errors.api_stats.iter() {
        metrics.set(API_REQUESTS_ERRORS_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in http_stats.total_s35xx_errors.api_stats.iter() {
        metrics.set(API_REQUESTS5XX_ERRORS_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in http_stats.total_s34xx_errors.api_stats.iter() {
        metrics.set(API_REQUESTS4XX_ERRORS_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in http_stats.total_s3_canceled.api_stats.iter() {
        metrics.set(API_REQUESTS_CANCELED_TOTAL, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    Ok(())
}

// loadAPIRequestsTTFBMetrics - loads S3 TTFB metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn load_api_requests_ttfb_metrics(_ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let rename_labels: HashMap<String, String> = HashMap::from([("api".to_string(), "name".to_string())]);
    metrics.set_histogram(API_REQUESTS_TTFB_SECONDS_DISTRIBUTION, &HTTP_REQUESTS_DURATION, &HistogramSelection { rename_labels: &rename_labels, bucket_filter: &[], extra_labels: &["type", "s3"] });
    Ok(())
}

// loadAPIRequestsNetworkMetrics - loads S3 network metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn load_api_requests_network_metrics(tele: &'static TeleState, _ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    let conn_stats = tele.conn_stats.to_server_conn_stats();
    metrics.set(API_TRAFFIC_SENT_BYTES, conn_stats.s3_output_bytes as f64, &["type", "s3"]);
    metrics.set(API_TRAFFIC_RECV_BYTES, conn_stats.s3_input_bytes as f64, &["type", "s3"]);
    Ok(())
}

// Metric Descriptions for bucket level S3 metrics.
pub(crate) static BUCKET_API_TRAFFIC_SENT_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_TRAFFIC_SENT_BYTES,
    "Total number of bytes received for a bucket", &["bucket", "type"]));
pub(crate) static BUCKET_API_TRAFFIC_RECV_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_TRAFFIC_RECV_BYTES,
    "Total number of bytes sent for a bucket", &["bucket", "type"]));

pub(crate) static BUCKET_API_REQUESTS_IN_FLIGHT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(API_REQUESTS_IN_FLIGHT_TOTAL,
    "Total number of requests currently in flight for a bucket", &["bucket", "name", "type"]));
pub(crate) static BUCKET_API_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_TOTAL,
    "Total number of requests for a bucket", &["bucket", "name", "type"]));
pub(crate) static BUCKET_API_REQUESTS_CANCELED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_CANCELED_TOTAL,
    "Total number of requests canceled by the client for a bucket", &["bucket", "name", "type"]));
pub(crate) static BUCKET_API_REQUESTS4XX_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS4XX_ERRORS_TOTAL,
    "Total number of requests with 4xx errors for a bucket", &["bucket", "name", "type"]));
pub(crate) static BUCKET_API_REQUESTS5XX_ERRORS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS5XX_ERRORS_TOTAL,
    "Total number of requests with 5xx errors for a bucket", &["bucket", "name", "type"]));

pub(crate) static BUCKET_API_REQUESTS_TTFB_SECONDS_DISTRIBUTION_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(API_REQUESTS_TTFB_SECONDS_DISTRIBUTION,
    "Distribution of time to first byte across API calls for a bucket",
    &["bucket", "name", "le", "type"]));

// loadBucketAPIHTTPMetrics - loads bucket level S3 HTTP metrics.
//
// This is a `MetricsLoaderFn`.
//
// This includes bucket level S3 HTTP metrics and S3 network in/out metrics.
pub(crate) fn load_bucket_apihttp_metrics(tele: &'static TeleState, _ctx: &Ctx, metrics: &mut MetricValues, _cache: &MetricsCache, buckets: &[String]) -> Result<()> {
    for (bucket, traffic) in tele.bucket_conn_stats.get_bucket_s3_in_out_bytes(buckets).unwrap_or_default().iter() {
        if traffic.in_ > 0 {
            metrics.set(API_TRAFFIC_SENT_BYTES, traffic.in_ as f64, &["bucket", bucket.as_str(), "type", "s3"]);
        }
        if traffic.out > 0 {
            metrics.set(API_TRAFFIC_RECV_BYTES, traffic.out as f64, &["bucket", bucket.as_str(), "type", "s3"]);
        }

        let http_stats = tele.bucket_http_stats.load(bucket);
        let per_api = [
            (API_REQUESTS_IN_FLIGHT_TOTAL, http_stats.current_s3_requests.load(false)),
            (API_REQUESTS_TOTAL, http_stats.total_s3_requests.load(false)),
            (API_REQUESTS_CANCELED_TOTAL, http_stats.total_s3_canceled.load(false)),
            (API_REQUESTS4XX_ERRORS_TOTAL, http_stats.total_s34xx_errors.load(false)),
            (API_REQUESTS5XX_ERRORS_TOTAL, http_stats.total_s35xx_errors.load(false)),
        ];
        for (name, counts) in per_api.iter() {
            for (api, count) in counts.iter() {
                metrics.set(name.clone(), *count as f64, &["bucket", bucket.as_str(), "name", api.as_str(), "type", "s3"]);
            }
        }
    }

    Ok(())
}

// loadBucketAPITTFBMetrics - loads bucket S3 TTFB metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn load_bucket_apittfb_metrics(_ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache, buckets: &[String]) -> Result<()> {
    let rename_labels: HashMap<String, String> = HashMap::from([("api".to_string(), "name".to_string())]);
    metrics.set_histogram(API_REQUESTS_TTFB_SECONDS_DISTRIBUTION, &BUCKET_HTTP_REQUESTS_DURATION, &HistogramSelection { rename_labels: &rename_labels, bucket_filter: buckets, extra_labels: &["type", "s3"] });
    Ok(())
}
