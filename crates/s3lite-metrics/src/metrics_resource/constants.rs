use crate::cmd::MetricName;
use std::time::Duration;
use std::borrow::Cow;

// github.com/prometheus/client_golang/prometheus

pub const RESOURCE_METRICS_COLLECTION_INTERVAL: Duration = Duration::from_secs(60);

// drive stats
pub const TOTAL_INODES: MetricName = Cow::Borrowed("total_inodes");

pub const READS_PER_SEC: MetricName = Cow::Borrowed("reads_per_sec");

pub const WRITES_PER_SEC: MetricName = Cow::Borrowed("writes_per_sec");

pub const READS_KB_PER_SEC: MetricName = Cow::Borrowed("reads_kb_per_sec");

pub const WRITES_KB_PER_SEC: MetricName = Cow::Borrowed("writes_kb_per_sec");

pub const READS_AWAIT: MetricName = Cow::Borrowed("reads_await");

pub const WRITES_AWAIT: MetricName = Cow::Borrowed("writes_await");

pub const PERC_UTIL: MetricName = Cow::Borrowed("perc_util");

pub const USED_INODES: MetricName = Cow::Borrowed("used_inodes");

// network stats
pub const INTERFACE_RX_BYTES: MetricName = Cow::Borrowed("rx_bytes");

pub const INTERFACE_RX_ERRORS: MetricName = Cow::Borrowed("rx_errors");

pub const INTERFACE_TX_BYTES: MetricName = Cow::Borrowed("tx_bytes");

pub const INTERFACE_TX_ERRORS: MetricName = Cow::Borrowed("tx_errors");

// cpu stats
pub const CPU_USER: MetricName = Cow::Borrowed("user");

pub const CPU_SYSTEM: MetricName = Cow::Borrowed("system");

pub const CPU_NICE: MetricName = Cow::Borrowed("nice");

pub const CPU_STEAL: MetricName = Cow::Borrowed("steal");

pub const CPU_LOAD1: MetricName = Cow::Borrowed("load1");

pub const CPU_LOAD5: MetricName = Cow::Borrowed("load5");

pub const CPU_LOAD15: MetricName = Cow::Borrowed("load15");

pub const CPU_LOAD1_PERC: MetricName = Cow::Borrowed("load1_perc");

pub const CPU_LOAD5_PERC: MetricName = Cow::Borrowed("load5_perc");

pub const CPU_LOAD15_PERC: MetricName = Cow::Borrowed("load15_perc");
