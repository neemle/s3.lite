//! PORT OF go-src/cmd/metrics-v3-api.go (224 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use std::sync::LazyLock;
use crate::s3_client::pkg::set;

pub(crate) const apiRejectedAuthTotal: MetricName = Cow::Borrowed("rejected_auth_total");
pub(crate) const apiRejectedHeaderTotal: MetricName = Cow::Borrowed("rejected_header_total");
pub(crate) const apiRejectedTimestampTotal: MetricName = Cow::Borrowed("rejected_timestamp_total");
pub(crate) const apiRejectedInvalidTotal: MetricName = Cow::Borrowed("rejected_invalid_total");

pub(crate) const apiRequestsWaitingTotal: MetricName = Cow::Borrowed("waiting_total");
pub(crate) const apiRequestsIncomingTotal: MetricName = Cow::Borrowed("incoming_total");

pub(crate) const apiRequestsInFlightTotal: MetricName = Cow::Borrowed("inflight_total");
pub(crate) const apiRequestsTotal: MetricName = Cow::Borrowed("total");
pub(crate) const apiRequestsErrorsTotal: MetricName = Cow::Borrowed("errors_total");
pub(crate) const apiRequests5xxErrorsTotal: MetricName = Cow::Borrowed("5xx_errors_total");
pub(crate) const apiRequests4xxErrorsTotal: MetricName = Cow::Borrowed("4xx_errors_total");
pub(crate) const apiRequestsCanceledTotal: MetricName = Cow::Borrowed("canceled_total");

pub(crate) const apiRequestsTTFBSecondsDistribution: MetricName = Cow::Borrowed("ttfb_seconds_distribution");

pub(crate) const apiTrafficSentBytes: MetricName = Cow::Borrowed("traffic_sent_bytes");
pub(crate) const apiTrafficRecvBytes: MetricName = Cow::Borrowed("traffic_received_bytes");

pub(crate) static apiRejectedAuthTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRejectedAuthTotal,
    "Total number of requests rejected for auth failure", &["type"]));
pub(crate) static apiRejectedHeaderTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRejectedHeaderTotal,
    "Total number of requests rejected for invalid header", &["type"]));
pub(crate) static apiRejectedTimestampTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRejectedTimestampTotal,
    "Total number of requests rejected for invalid timestamp", &["type"]));
pub(crate) static apiRejectedInvalidTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRejectedInvalidTotal,
    "Total number of invalid requests", &["type"]));

pub(crate) static apiRequestsWaitingTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(apiRequestsWaitingTotal,
    "Total number of requests in the waiting queue", &["type"]));
pub(crate) static apiRequestsIncomingTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(apiRequestsIncomingTotal,
    "Total number of incoming requests", &["type"]));

pub(crate) static apiRequestsInFlightTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(apiRequestsInFlightTotal,
    "Total number of requests currently in flight", &["name", "type"]));
pub(crate) static apiRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsTotal,
    "Total number of requests", &["name", "type"]));
pub(crate) static apiRequestsErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsErrorsTotal,
    "Total number of requests with (4xx and 5xx) errors", &["name", "type"]));
pub(crate) static apiRequests5xxErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequests5xxErrorsTotal,
    "Total number of requests with 5xx errors", &["name", "type"]));
pub(crate) static apiRequests4xxErrorsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequests4xxErrorsTotal,
    "Total number of requests with 4xx errors", &["name", "type"]));
pub(crate) static apiRequestsCanceledTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsCanceledTotal,
    "Total number of requests canceled by the client", &["name", "type"]));

pub(crate) static apiRequestsTTFBSecondsDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsTTFBSecondsDistribution,
    "Distribution of time to first byte across API calls", &["name", "type", "le"]));

pub(crate) static apiTrafficSentBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiTrafficSentBytes,
    "Total number of bytes sent", &["type"]));
pub(crate) static apiTrafficRecvBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiTrafficRecvBytes,
    "Total number of bytes received", &["type"]));

// loadAPIRequestsHTTPMetrics - reads S3 HTTP metrics.
//
// This is a `MetricsLoaderFn`.
//
// This includes node level S3 HTTP metrics.
//
// This function currently ignores `opts`.
pub(crate) fn loadAPIRequestsHTTPMetrics(tele: &'static TeleState, _ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    // Collect node level S3 HTTP metrics.
    let httpStats = tele.http_stats.toServerHTTPStats(false);

    // Currently we only collect S3 API related stats, so we set the "type"
    // label to "s3".

    m.Set(apiRejectedAuthTotal, httpStats.TotalS3RejectedAuth as f64, &["type", "s3"]);
    m.Set(apiRejectedTimestampTotal, httpStats.TotalS3RejectedTime as f64, &["type", "s3"]);
    m.Set(apiRejectedHeaderTotal, httpStats.TotalS3RejectedHeader as f64, &["type", "s3"]);
    m.Set(apiRejectedInvalidTotal, httpStats.TotalS3RejectedInvalid as f64, &["type", "s3"]);
    m.Set(apiRequestsWaitingTotal, httpStats.S3RequestsInQueue as f64, &["type", "s3"]);
    m.Set(apiRequestsIncomingTotal, httpStats.S3RequestsIncoming as f64, &["type", "s3"]);

    for (name, value) in httpStats.CurrentS3Requests.APIStats.iter() {
        m.Set(apiRequestsInFlightTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in httpStats.TotalS3Requests.APIStats.iter() {
        m.Set(apiRequestsTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in httpStats.TotalS3Errors.APIStats.iter() {
        m.Set(apiRequestsErrorsTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in httpStats.TotalS35xxErrors.APIStats.iter() {
        m.Set(apiRequests5xxErrorsTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in httpStats.TotalS34xxErrors.APIStats.iter() {
        m.Set(apiRequests4xxErrorsTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    for (name, value) in httpStats.TotalS3Canceled.APIStats.iter() {
        m.Set(apiRequestsCanceledTotal, *value as f64, &["name", name.as_str(), "type", "s3"]);
    }
    Ok(())
}

// loadAPIRequestsTTFBMetrics - loads S3 TTFB metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn loadAPIRequestsTTFBMetrics(_ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let renameLabels: HashMap<String, String> = HashMap::from([("api".to_string(), "name".to_string())]);
    let labelsFilter: HashMap<String, set::StringSet> = HashMap::new();
    m.SetHistogram(apiRequestsTTFBSecondsDistribution, &httpRequestsDuration, &labelsFilter, &renameLabels, &[],
        &["type", "s3"]);
    Ok(())
}

// loadAPIRequestsNetworkMetrics - loads S3 network metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn loadAPIRequestsNetworkMetrics(tele: &'static TeleState, _ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let connStats = tele.conn_stats.toServerConnStats();
    m.Set(apiTrafficSentBytes, connStats.s3OutputBytes as f64, &["type", "s3"]);
    m.Set(apiTrafficRecvBytes, connStats.s3InputBytes as f64, &["type", "s3"]);
    Ok(())
}

// Metric Descriptions for bucket level S3 metrics.
pub(crate) static bucketAPITrafficSentBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiTrafficSentBytes,
    "Total number of bytes received for a bucket", &["bucket", "type"]));
pub(crate) static bucketAPITrafficRecvBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiTrafficRecvBytes,
    "Total number of bytes sent for a bucket", &["bucket", "type"]));

pub(crate) static bucketAPIRequestsInFlightMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(apiRequestsInFlightTotal,
    "Total number of requests currently in flight for a bucket", &["bucket", "name", "type"]));
pub(crate) static bucketAPIRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsTotal,
    "Total number of requests for a bucket", &["bucket", "name", "type"]));
pub(crate) static bucketAPIRequestsCanceledMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsCanceledTotal,
    "Total number of requests canceled by the client for a bucket", &["bucket", "name", "type"]));
pub(crate) static bucketAPIRequests4xxErrorsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequests4xxErrorsTotal,
    "Total number of requests with 4xx errors for a bucket", &["bucket", "name", "type"]));
pub(crate) static bucketAPIRequests5xxErrorsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequests5xxErrorsTotal,
    "Total number of requests with 5xx errors for a bucket", &["bucket", "name", "type"]));

pub(crate) static bucketAPIRequestsTTFBSecondsDistributionMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(apiRequestsTTFBSecondsDistribution,
    "Distribution of time to first byte across API calls for a bucket",
    &["bucket", "name", "le", "type"]));

// loadBucketAPIHTTPMetrics - loads bucket level S3 HTTP metrics.
//
// This is a `MetricsLoaderFn`.
//
// This includes bucket level S3 HTTP metrics and S3 network in/out metrics.
pub(crate) fn loadBucketAPIHTTPMetrics(tele: &'static TeleState, _ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache, buckets: &[String]) -> Result<()> {
    if buckets.is_empty() {
        return Ok(());
    }
    for (bucket, inOut) in tele.bucket_conn_stats.getBucketS3InOutBytes(buckets).unwrap_or_default().iter() {
        let recvBytes = inOut.In;
        if recvBytes > 0 {
            m.Set(apiTrafficSentBytes, recvBytes as f64, &["bucket", bucket.as_str(), "type", "s3"]);
        }
        let sentBytes_ = inOut.Out;
        if sentBytes_ > 0 {
            m.Set(apiTrafficRecvBytes, sentBytes_ as f64, &["bucket", bucket.as_str(), "type", "s3"]);
        }

        let httpStats = tele.bucket_http_stats.load(bucket);
        for (k, v) in httpStats.currentS3Requests.Load(false).iter() {
            m.Set(apiRequestsInFlightTotal, *v as f64, &["bucket", bucket.as_str(), "name", k.as_str(), "type", "s3"]);
        }

        for (k, v) in httpStats.totalS3Requests.Load(false).iter() {
            m.Set(apiRequestsTotal, *v as f64, &["bucket", bucket.as_str(), "name", k.as_str(), "type", "s3"]);
        }

        for (k, v) in httpStats.totalS3Canceled.Load(false).iter() {
            m.Set(apiRequestsCanceledTotal, *v as f64, &["bucket", bucket.as_str(), "name", k.as_str(), "type", "s3"]);
        }

        for (k, v) in httpStats.totalS34xxErrors.Load(false).iter() {
            m.Set(apiRequests4xxErrorsTotal, *v as f64, &["bucket", bucket.as_str(), "name", k.as_str(), "type", "s3"]);
        }

        for (k, v) in httpStats.totalS35xxErrors.Load(false).iter() {
            m.Set(apiRequests5xxErrorsTotal, *v as f64, &["bucket", bucket.as_str(), "name", k.as_str(), "type", "s3"]);
        }
    }

    Ok(())
}

// loadBucketAPITTFBMetrics - loads bucket S3 TTFB metrics.
//
// This is a `MetricsLoaderFn`.
pub(crate) fn loadBucketAPITTFBMetrics(_ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache, buckets: &[String]) -> Result<()> {
    let renameLabels: HashMap<String, String> = HashMap::from([("api".to_string(), "name".to_string())]);
    let labelsFilter: HashMap<String, set::StringSet> = HashMap::new();
    m.SetHistogram(apiRequestsTTFBSecondsDistribution, &bucketHTTPRequestsDuration, &labelsFilter, &renameLabels,
        buckets, &["type", "s3"]);
    Ok(())
}
