use crate::cmd::{
    MetricName,
    MetricTypeV2,
};
use std::borrow::Cow;

pub const KMS_REQUESTS_FAIL: MetricName = Cow::Borrowed("request_failure");

pub const WEBHOOK_ONLINE: MetricName = Cow::Borrowed("online");

pub const SERVER_NAME: &str = "server";

pub const HISTOGRAM_METRIC: MetricTypeV2 = Cow::Borrowed("histogramMetric");
