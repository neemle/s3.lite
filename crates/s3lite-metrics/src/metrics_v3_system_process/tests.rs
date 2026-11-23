//! The v3 process metrics: what the limits and the open files of the process report, and what a process that cannot read
//! its /proc reports.

use s3lite_ctx::Ctx;
use crate::metrics_v3_system_process::load_or_log;
use crate::metrics;
use s3lite_service_core::cmd::proc_self;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricValues;
use crate::SYSTEM_PROCESS_COLLECTOR_PATH;
use anyhow::anyhow;
use crate::load_proc_fs_metrics;
use crate::load_proc_limit_metrics;
use crate::load_proc_open_fds_metrics;
use crate::new_metric_groups;
use s3lite_service_core::cmd::new_metric_values;
fn fresh() -> MetricValues {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let collection = new_metric_groups(app);
    new_metric_values(collection.mg_map[&SYSTEM_PROCESS_COLLECTOR_PATH].descriptor_map.clone())
}

fn values(metrics: &MetricValues, name: &str) -> Vec<f64> {
    metrics.values.get(name).map(|samples| samples.iter().map(|sample| sample.value).collect()).unwrap_or_default()
}

#[test]
fn the_limits_of_the_process_are_reported_when_it_has_them() {
    let mut metrics = fresh();
    load_proc_limit_metrics(&proc_self::ProcLimits { open_files: 1_024, address_space: 4_096 }, &mut metrics);
    assert_eq!((values(&metrics, "file_descriptor_limit_total"), values(&metrics, "virtual_memory_max_bytes")), (vec![1_024.0], vec![4_096.0]));
    let mut unlimited = fresh();
    load_proc_limit_metrics(&proc_self::ProcLimits::default(), &mut unlimited);
    assert!(values(&unlimited, "file_descriptor_limit_total").is_empty() && values(&unlimited, "virtual_memory_max_bytes").is_empty());
}

#[test]
fn the_open_files_are_reported_when_there_are_any() {
    let mut metrics = fresh();
    load_proc_open_fds_metrics(12, &mut metrics);
    assert_eq!(values(&metrics, "file_descriptor_open_total"), vec![12.0]);
    let mut none = fresh();
    load_proc_open_fds_metrics(0, &mut none);
    assert!(values(&none, "file_descriptor_open_total").is_empty());
}

#[test]
fn a_part_of_proc_that_cannot_be_read_is_logged_and_what_can_be_read_is_loaded() {
    let mut metrics = fresh();
    let mut loaded = Vec::new();
    load_or_log(&Ctx::background(), Err::<u32, _>(anyhow!("/proc/self/io is gone")), |value| loaded.push(value));
    load_or_log(&Ctx::background(), Ok(7_u32), |value| loaded.push(value));
    assert_eq!(loaded, [7]);
    load_proc_fs_metrics(&Ctx::background(), &mut metrics);
    assert!(!values(&metrics, "resident_memory_bytes").is_empty(), "this process can read its own /proc");
}
