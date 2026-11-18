//! PORT OF go-src/cmd/metrics-v3-bucket-replication.go (155 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::borrow::Cow;
use std::sync::LazyLock;

pub(crate) const bucketReplLastHrFailedBytes: MetricName = Cow::Borrowed("last_hour_failed_bytes");
pub(crate) const bucketReplLastHrFailedCount: MetricName = Cow::Borrowed("last_hour_failed_count");
pub(crate) const bucketReplLastMinFailedBytes: MetricName = Cow::Borrowed("last_minute_failed_bytes");
pub(crate) const bucketReplLastMinFailedCount: MetricName = Cow::Borrowed("last_minute_failed_count");
pub(crate) const bucketReplLatencyMs: MetricName = Cow::Borrowed("latency_ms");
pub(crate) const bucketReplProxiedDeleteTaggingRequestsTotal: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_total");
pub(crate) const bucketReplProxiedGetRequestsFailures: MetricName = Cow::Borrowed("proxied_get_requests_failures");
pub(crate) const bucketReplProxiedGetRequestsTotal: MetricName = Cow::Borrowed("proxied_get_requests_total");
pub(crate) const bucketReplProxiedGetTaggingRequestsFailures: MetricName = Cow::Borrowed("proxied_get_tagging_requests_failures");
pub(crate) const bucketReplProxiedGetTaggingRequestsTotal: MetricName = Cow::Borrowed("proxied_get_tagging_requests_total");
pub(crate) const bucketReplProxiedHeadRequestsFailures: MetricName = Cow::Borrowed("proxied_head_requests_failures");
pub(crate) const bucketReplProxiedHeadRequestsTotal: MetricName = Cow::Borrowed("proxied_head_requests_total");
pub(crate) const bucketReplProxiedPutTaggingRequestsFailures: MetricName = Cow::Borrowed("proxied_put_tagging_requests_failures");
pub(crate) const bucketReplProxiedPutTaggingRequestsTotal: MetricName = Cow::Borrowed("proxied_put_tagging_requests_total");
pub(crate) const bucketReplSentBytes: MetricName = Cow::Borrowed("sent_bytes");
pub(crate) const bucketReplSentCount: MetricName = Cow::Borrowed("sent_count");
pub(crate) const bucketReplTotalFailedBytes: MetricName = Cow::Borrowed("total_failed_bytes");
pub(crate) const bucketReplTotalFailedCount: MetricName = Cow::Borrowed("total_failed_count");
pub(crate) const bucketReplProxiedDeleteTaggingRequestsFailures: MetricName = Cow::Borrowed("proxied_delete_tagging_requests_failures");
pub(crate) const bucketL: &str = "bucket";
pub(crate) const operationL: &str = "operation";
pub(crate) const targetArnL: &str = "targetArn";

pub(crate) static bucketReplLastHrFailedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(bucketReplLastHrFailedBytes,
    "Total number of bytes failed at least once to replicate in the last hour on a bucket",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplLastHrFailedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(bucketReplLastHrFailedCount,
    "Total number of objects which failed replication in the last hour on a bucket",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplLastMinFailedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(bucketReplLastMinFailedBytes,
    "Total number of bytes failed at least once to replicate in the last full minute on a bucket",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplLastMinFailedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(bucketReplLastMinFailedCount,
    "Total number of objects which failed replication in the last full minute on a bucket",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplLatencyMsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(bucketReplLatencyMs,
    "Replication latency on a bucket in milliseconds",
    &[bucketL, operationL, rangeL, targetArnL]));
pub(crate) static bucketReplProxiedDeleteTaggingRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedDeleteTaggingRequestsTotal,
    "Number of DELETE tagging requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedGetRequestsFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedGetRequestsFailures,
    "Number of failures in GET requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedGetRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedGetRequestsTotal,
    "Number of GET requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedGetTaggingRequestsFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedGetTaggingRequestsFailures,
    "Number of failures in GET tagging requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedGetTaggingRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedGetTaggingRequestsTotal,
    "Number of GET tagging requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedHeadRequestsFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedHeadRequestsFailures,
    "Number of failures in HEAD requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedHeadRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedHeadRequestsTotal,
    "Number of HEAD requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedPutTaggingRequestsFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedPutTaggingRequestsFailures,
    "Number of failures in PUT tagging requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedPutTaggingRequestsTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedPutTaggingRequestsTotal,
    "Number of PUT tagging requests proxied to replication target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplSentBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplSentBytes,
    "Total number of bytes replicated to the target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplSentCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplSentCount,
    "Total number of objects replicated to the target",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplTotalFailedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplTotalFailedBytes,
    "Total number of bytes failed at least once to replicate since server start",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplTotalFailedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplTotalFailedCount,
    "Total number of objects which failed replication since server start",
    &[bucketL, targetArnL]));
pub(crate) static bucketReplProxiedDeleteTaggingRequestsFailuresMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewCounterMD(bucketReplProxiedDeleteTaggingRequestsFailures,
    "Number of failures in DELETE tagging requests proxied to replication target",
    &[bucketL, targetArnL]));

// loadBucketReplicationMetrics - `BucketMetricsLoaderFn` for bucket replication metrics
// such as latency and sent bytes.
pub(crate) fn loadBucketReplicationMetrics(app: &AppState, ctx: &Ctx, m: &mut MetricValues, c: &metricsCache, buckets: &[String]) -> Result<()> {
    if app.repl.site_replication_sys.isEnabled() {
        return Ok(());
    }

    let dataUsageInfo = match c.dataUsageInfo.Get() {
        Ok(v) => v,
        Err(err) => {
            metricsLogIf(ctx, err, &[]);
            return Ok(());
        }
    };

    let replStats = currentReplicationStats(&app.repl);
    let bucketReplStats = s3lite_rt::block_on(replStats.getAllLatest(&dataUsageInfo.BucketsUsage)).unwrap_or_default();
    for bucket in buckets.iter() {
        if let Some(s) = bucketReplStats.get(bucket) {
            let stats = &s.ReplicationStats;
            if stats.hasReplicationUsage() {
                for (arn, stat) in stats.Stats.iter() {
                    let labels = [bucketL, bucket.as_str(), targetArnL, arn.as_str()];
                    m.Set(bucketReplLastHrFailedBytes, stat.Failed.LastHour.Bytes as f64, &labels);
                    m.Set(bucketReplLastHrFailedCount, stat.Failed.LastHour.Count, &labels);
                    m.Set(bucketReplLastMinFailedBytes, stat.Failed.LastMinute.Bytes as f64, &labels);
                    m.Set(bucketReplLastMinFailedCount, stat.Failed.LastMinute.Count, &labels);
                    m.Set(bucketReplProxiedDeleteTaggingRequestsTotal, s.ProxyStats.RmvTagTotal as f64, &labels);
                    m.Set(bucketReplProxiedGetRequestsFailures, s.ProxyStats.GetFailedTotal as f64, &labels);
                    m.Set(bucketReplProxiedGetRequestsTotal, s.ProxyStats.GetTotal as f64, &labels);
                    m.Set(bucketReplProxiedGetTaggingRequestsFailures, s.ProxyStats.GetTagFailedTotal as f64, &labels);
                    m.Set(bucketReplProxiedGetTaggingRequestsTotal, s.ProxyStats.GetTagTotal as f64, &labels);
                    m.Set(bucketReplProxiedHeadRequestsFailures, s.ProxyStats.HeadFailedTotal as f64, &labels);
                    m.Set(bucketReplProxiedHeadRequestsTotal, s.ProxyStats.HeadTotal as f64, &labels);
                    m.Set(bucketReplProxiedPutTaggingRequestsFailures, s.ProxyStats.PutTagFailedTotal as f64, &labels);
                    m.Set(bucketReplProxiedPutTaggingRequestsTotal, s.ProxyStats.PutTagTotal as f64, &labels);
                    m.Set(bucketReplSentCount, stat.ReplicatedCount as f64, &labels);
                    m.Set(bucketReplTotalFailedBytes, stat.Failed.Totals.Bytes as f64, &labels);
                    m.Set(bucketReplTotalFailedCount, stat.Failed.Totals.Count, &labels);
                    m.Set(bucketReplProxiedDeleteTaggingRequestsFailures, s.ProxyStats.RmvTagFailedTotal as f64, &labels);
                    m.Set(bucketReplSentBytes, stat.ReplicatedSize as f64, &labels);

                    SetHistogramValues(m, bucketReplLatencyMs, &stat.Latency.getUploadLatency().into_iter().map(|(k, v)| (k, v as f64)).collect::<std::collections::HashMap<String, f64>>(), &[bucketL, bucket.as_str(), operationL, "upload", targetArnL, arn.as_str()]);
                }
            }
        }
    }

    Ok(())
}
