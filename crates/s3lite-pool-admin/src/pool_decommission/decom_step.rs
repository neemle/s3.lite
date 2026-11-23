use crate::prelude::*;
use crate::*;
use s3lite_time::Timestamp;

// What one finished decommission step reports to the trace subscribers.
pub struct DecomStep<'a> {
    pub(super) metric: DecomMetric,
    pub(super) pool_idx: usize,
    pub(super) start_time: Timestamp,
    pub(super) duration: Duration,
    pub(super) path: &'a str,
    pub(super) err: Option<&'a Error>,
    pub(super) size: i64,
}
