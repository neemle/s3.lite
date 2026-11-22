//! Items lowered out of `cmd/metrics_realtime` so that the crates form a DAG (services split, phase A).



use std::collections::HashSet;
#[derive(Clone, Default)]
pub struct CollectMetricsOpts {
    pub hosts: HashSet<String>,
    pub disks: HashSet<String>,
    pub job_id: String,
    pub dep_id: String,
}
