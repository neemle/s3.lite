use crate::{AppState, admin_types};
use std::time::Duration;
use crate::prelude::Error;
use crate::domain::kernel::units;
use crate::batch_handlers::constants::{BATCH_JOB_METRIC_EXPIRE, BATCH_JOB_METRIC_KEY_ROTATION, BATCH_JOB_METRIC_REPLICATION};
use crate::batch_handlers::batch_job_metric::BatchJobMetric;
use crate::batch_handlers::obj_trace_infoer::ObjTraceInfoer;

// What the trace of one run of a batch job reports: the metric, the job, the attempt and when it started.
pub(super) struct BatchJobTrace {
    pub(super) metric: BatchJobMetric,
    pub(super) job: String,
    pub(super) start_time: std::time::SystemTime,
    pub(super) attempts: i64,
}

impl BatchJobTrace {
// The trace type of the metric; none for a metric of no known kind.
    fn specific_type(&self) -> Option<admin_types::TraceType> {
        match self.metric {
            BATCH_JOB_METRIC_REPLICATION => Some(admin_types::TRACE_BATCH_REPLICATION),
            BATCH_JOB_METRIC_KEY_ROTATION => Some(admin_types::TRACE_BATCH_KEY_ROTATION),
            BATCH_JOB_METRIC_EXPIRE => Some(admin_types::TRACE_BATCH_EXPIRE),
            _ => None,
        }
    }

pub(super) fn info(&self, duration: Duration, object: &dyn ObjTraceInfoer, error: Option<&Error>) -> admin_types::TraceInfo {
        let metric_name = self.metric.string();
        let func_name = if self.attempts > 0 {
            format!("{}() (job-name={},attempts={})", metric_name, self.job, units::ordinal(self.attempts))
        } else {
            format!("{}() (job-name={})", metric_name, self.job)
        };
        admin_types::TraceInfo {
            trace_type: self.specific_type().unwrap_or(admin_types::TRACE_BATCH_REPLICATION),
            time: self.start_time.into(),
            node_name: String::new(),
            func_name,
            duration,
            path: format!("{} (versionID={})", object.trace_obj_name(), object.trace_version_id()),
            error: error.map(ToString::to_string).unwrap_or_default(),
            ..Default::default()
        }
    }

// Publishes the trace of one object to the subscribers that listen for batch jobs.
    pub(super) fn publish(&self, app: &'static AppState, object: &dyn ObjTraceInfoer, error: Option<&Error>) {
        let host = app.host_ports();
        let duration = self.start_time.elapsed().unwrap_or_default();
        let bus = &app.tele.trace;
        // (TRACE_BATCH is the union of the kinds: a subscriber of one kind is one of it.)
        if bus.num_subscribers(admin_types::TRACE_BATCH) > 0 {
            let mut trace_info = self.info(duration, object, error);
            trace_info.node_name = host.node.local_node_name().to_string();
            bus.publish(trace_info);
        }
    }
}
#[cfg(test)]
#[path = "batch_job_trace_tests.rs"]
mod batch_job_trace_tests;
