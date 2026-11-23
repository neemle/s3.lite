use std::time::Duration;
use crate::batch_handlers::batch_job_metric::BatchJobMetric;

// Keep the completed/failed job stats 3 days before removing it
pub(crate) const OLD_JOBS_EXPIRATION: Duration = Duration::from_secs(3 * 24 * 60 * 60);

// How often the metrics of the finished jobs that are old are purged.
pub const BATCH_METRICS_PURGE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

pub const REDACTED_TEXT: &str = "**REDACTED**";

pub const BATCH_REPL_NAME: &str = "batch-replicate.bin";

pub(crate) const BATCH_REPL_FORMAT: u16 = 1;

pub(crate) const BATCH_REPL_VERSION_V1: u16 = 1;

pub(crate) const BATCH_REPL_VERSION: u16 = BATCH_REPL_VERSION_V1;

// The envelope rejects old decoders before they can ignore Submitter.
pub const BATCH_JOB_ENVELOPE: &str = "SILO-BATCH\x02";

pub const BATCH_AUTHORIZED_REPORT_VERSION: u16 = 2;

pub const BATCH_JOB_PREFIX: &str = "batch-jobs";

pub const BATCH_JOB_REPORTS_PREFIX: &str = "batch-jobs/reports";

// batchJobPrefix + "/reports"

pub(crate) const BATCH_REPL_JOB_API_VERSION: &str = "v1";

pub(crate) const BATCH_REPL_JOB_DEFAULT_RETRIES: i64 = 3;

pub(crate) const BATCH_REPL_JOB_DEFAULT_RETRY_DELAY: i64 = 1_000_000_000;

pub(super) const WALK_QUORUM_ENV: &str = "_S3LITE_BATCH_REPLICATION_WALK_QUORUM";

pub const BATCH_JOB_METRIC_REPLICATION: BatchJobMetric = BatchJobMetric(0);

pub const BATCH_JOB_METRIC_KEY_ROTATION: BatchJobMetric = BatchJobMetric(1);

pub const BATCH_JOB_METRIC_EXPIRE: BatchJobMetric = BatchJobMetric(2);
