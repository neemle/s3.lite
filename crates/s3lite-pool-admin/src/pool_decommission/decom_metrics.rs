use crate::prelude::*;
use crate::*;
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::pool_decommission::decom_step::DecomStep;
use crate::pool_decommission::decom_audit::decom_trace;

//msgp:ignore decomMetrics
pub struct DecomMetrics {}

impl DecomMetrics {
pub fn log(&self, deps: &ObjectLayerDeps, metric: DecomMetric, pool_idx: usize, paths: &[String]) -> Box<dyn Fn(i64, Option<&Error>) + Send + Sync> {
        let start_time = Timestamp::now();
        let paths: Vec<String> = paths.to_vec();
        let (runtime, tele) = (deps.host, deps.tele);
        Box::new(move |size: i64, err: Option<&Error>| {
            let duration = (Timestamp::now() - start_time).to_std().unwrap_or_default();
            if tele.trace.num_subscribers(admin_types::TRACE_DECOMMISSION) > 0 {
                tele.trace.publish(decom_trace(runtime, DecomStep { metric, pool_idx, start_time, duration, path: &paths.join(" "), err, size }));
            }
        })
    }
}
