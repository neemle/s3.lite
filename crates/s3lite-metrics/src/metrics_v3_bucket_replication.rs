//! PORT OF go-src/cmd/metrics-v3-bucket-replication.go (155 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use s3lite_types::cmd::BucketReplicationStat;
use s3lite_types::cmd::BucketStats;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_service_core::cmd::RANGE_L;
use anyhow::Result;
use s3lite_service_core::cmd::current_replication_stats;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_service_core::cmd::set_histogram_values;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use std::sync::LazyLock;

pub(crate) const BUCKET_REPL_LAST_HR_FAILED_BYTES: MetricName = Cow::Borrowed("last_hour_failed_bytes");
pub(crate) const BUCKET_REPL_LAST_HR_FAILED_COUNT: MetricName = Cow::Borrowed("last_hour_failed_count");
pub(crate) const BUCKET_REPL_LAST_MIN_FAILED_BYTES: MetricName = Cow::Borrowed("last_minute_failed_bytes");
pub(crate) const BUCKET_REPL_LAST_MIN_FAILED_COUNT: MetricName = Cow::Borrowed("last_minute_failed_count");
pub(crate) const BUCKET_REPL_LATENCY_MS: MetricName = Cow::Borrowed("latency_ms");
pub(crate) const BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_total");
pub(crate) const BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_get_requests_failures");
pub(crate) const BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_get_requests_total");
pub(crate) const BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_get_tagging_requests_failures");
pub(crate) const BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_get_tagging_requests_total");
pub(crate) const BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_head_requests_failures");
pub(crate) const BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_head_requests_total");
pub(crate) const BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_put_tagging_requests_failures");
pub(crate) const BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL: MetricName = Cow::Borrowed("proxied_put_tagging_requests_total");
pub(crate) const BUCKET_REPL_SENT_BYTES: MetricName = Cow::Borrowed("sent_bytes");
pub(crate) const BUCKET_REPL_SENT_COUNT: MetricName = Cow::Borrowed("sent_count");
pub(crate) const BUCKET_REPL_TOTAL_FAILED_BYTES: MetricName = Cow::Borrowed("total_failed_bytes");
pub(crate) const BUCKET_REPL_TOTAL_FAILED_COUNT: MetricName = Cow::Borrowed("total_failed_count");
pub(crate) const BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_failures");
pub(crate) const BUCKET_L: &str = "bucket";
pub(crate) const OPERATION_L: &str = "operation";
pub(crate) const TARGET_ARN_L: &str = "targetArn";

pub(crate) static BUCKET_REPL_LAST_HR_FAILED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(BUCKET_REPL_LAST_HR_FAILED_BYTES,
    "Total number of bytes failed at least once to replicate in the last hour on a bucket",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_LAST_HR_FAILED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(BUCKET_REPL_LAST_HR_FAILED_COUNT,
    "Total number of objects which failed replication in the last hour on a bucket",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_LAST_MIN_FAILED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(BUCKET_REPL_LAST_MIN_FAILED_BYTES,
    "Total number of bytes failed at least once to replicate in the last full minute on a bucket",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_LAST_MIN_FAILED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(BUCKET_REPL_LAST_MIN_FAILED_COUNT,
    "Total number of objects which failed replication in the last full minute on a bucket",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_LATENCY_MS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(BUCKET_REPL_LATENCY_MS,
    "Replication latency on a bucket in milliseconds",
    &[BUCKET_L, OPERATION_L, RANGE_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL,
    "Number of DELETE tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES,
    "Number of failures in GET requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL,
    "Number of GET requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES,
    "Number of failures in GET tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL,
    "Number of GET tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES,
    "Number of failures in HEAD requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL,
    "Number of HEAD requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES,
    "Number of failures in PUT tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL,
    "Number of PUT tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_SENT_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_SENT_BYTES,
    "Total number of bytes replicated to the target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_SENT_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_SENT_COUNT,
    "Total number of objects replicated to the target",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_TOTAL_FAILED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_TOTAL_FAILED_BYTES,
    "Total number of bytes failed at least once to replicate since server start",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_TOTAL_FAILED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_TOTAL_FAILED_COUNT,
    "Total number of objects which failed replication since server start",
    &[BUCKET_L, TARGET_ARN_L]));
pub(crate) static BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_counter_md(BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES,
    "Number of failures in DELETE tagging requests proxied to replication target",
    &[BUCKET_L, TARGET_ARN_L]));

// loadBucketReplicationMetrics - `BucketMetricsLoaderFn` for bucket replication metrics
// such as latency and sent bytes.
/// Sets the replication metrics of one bucket for one replication target.
fn set_target_replication_metrics(metrics: &mut MetricValues, bucket: &str, target_arn: &str, bucket_stats: &BucketStats, stat: &BucketReplicationStat) {
    let labels = [BUCKET_L, bucket, TARGET_ARN_L, target_arn];
    let proxy = &bucket_stats.proxy_stats;
    let samples = [
        (BUCKET_REPL_LAST_HR_FAILED_BYTES, stat.failed.last_hour.bytes as f64),
        (BUCKET_REPL_LAST_HR_FAILED_COUNT, stat.failed.last_hour.count),
        (BUCKET_REPL_LAST_MIN_FAILED_BYTES, stat.failed.last_minute.bytes as f64),
        (BUCKET_REPL_LAST_MIN_FAILED_COUNT, stat.failed.last_minute.count),
        (BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_TOTAL, proxy.rmv_tag_total as f64),
        (BUCKET_REPL_PROXIED_GET_REQUESTS_FAILURES, proxy.get_failed_total as f64),
        (BUCKET_REPL_PROXIED_GET_REQUESTS_TOTAL, proxy.get_total as f64),
        (BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_FAILURES, proxy.get_tag_failed_total as f64),
        (BUCKET_REPL_PROXIED_GET_TAGGING_REQUESTS_TOTAL, proxy.get_tag_total as f64),
        (BUCKET_REPL_PROXIED_HEAD_REQUESTS_FAILURES, proxy.head_failed_total as f64),
        (BUCKET_REPL_PROXIED_HEAD_REQUESTS_TOTAL, proxy.head_total as f64),
        (BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_FAILURES, proxy.put_tag_failed_total as f64),
        (BUCKET_REPL_PROXIED_PUT_TAGGING_REQUESTS_TOTAL, proxy.put_tag_total as f64),
        (BUCKET_REPL_SENT_COUNT, stat.replicated_count as f64),
        (BUCKET_REPL_TOTAL_FAILED_BYTES, stat.failed.totals.bytes as f64),
        (BUCKET_REPL_TOTAL_FAILED_COUNT, stat.failed.totals.count),
        (BUCKET_REPL_PROXIED_DELETE_TAGGING_REQUESTS_FAILURES, proxy.rmv_tag_failed_total as f64),
        (BUCKET_REPL_SENT_BYTES, stat.replicated_size as f64),
    ];
    for (name, value) in samples {
        metrics.set(name, value, &labels);
    }
    let latency: HashMap<String, f64> = stat.latency.get_upload_latency().into_iter().map(|(range, count)| (range, count as f64)).collect();
    set_histogram_values(metrics, BUCKET_REPL_LATENCY_MS, &latency, &[BUCKET_L, bucket, OPERATION_L, "upload", TARGET_ARN_L, target_arn]);
}

/// Sets the replication metrics of a bucket for each of its targets, when it replicated anything.
fn set_bucket_replication_metrics(metrics: &mut MetricValues, bucket: &str, bucket_stats: &BucketStats) {
    let replication = &bucket_stats.replication_stats;
    for (arn, stat) in replication.stats.iter().filter(|_| replication.has_replication_usage()) {
        set_target_replication_metrics(metrics, bucket, arn, bucket_stats, stat);
    }
}

pub(crate) fn load_bucket_replication_metrics(app: &AppState, ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache, buckets: &[String]) -> Result<()> {
    if app.repl.site_replication_sys.is_enabled() {
        return Ok(());
    }

    let data_usage_info = match cache.data_usage_info.get_value() {
        Ok(data_usage_info) => data_usage_info,
        Err(error) => {
            metrics_log_if(ctx, error, &[]);
            return Ok(());
        }
    };

    let bucket_repl_stats = s3lite_rt::block_on(current_replication_stats(&app.repl).get_all_latest(&data_usage_info.buckets_usage)).unwrap_or_default();
    for bucket in buckets.iter() {
        bucket_repl_stats.get(bucket).iter().for_each(|bucket_stats| set_bucket_replication_metrics(metrics, bucket, bucket_stats));
    }

    Ok(())
}

#[cfg(test)]
mod tests;
