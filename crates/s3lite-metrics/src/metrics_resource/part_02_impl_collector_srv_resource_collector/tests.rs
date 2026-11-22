//! The resource metrics as v2 metrics: one gauge per resource, with its average and maximum for the resources that have
//! them, and the group that reports what the collection cycles recorded.

use s3lite_service_core::cmd::AppState;
use s3lite_metrics_types::CPU_IDLE;
use s3lite_service_core::cmd::CPU_SUBSYSTEM;
use s3lite_service_core::cmd::DRIVE_SUBSYSTEM;
use s3lite_service_core::cmd::GAUGE_METRIC;
use std::collections::HashMap;
use s3lite_service_core::cmd::MEM_SUBSYSTEM;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::NODE_METRIC_NAMESPACE;
use crate::READS_PER_SEC;
use s3lite_service_core::cmd::ResourceMetric;
use crate::SERVER_NAME;
use crate::TOTAL_METRIC;
use crate::USED_BYTES;
use s3lite_service_core::cmd::get_resource_metric_description;
use s3lite_service_core::cmd::get_resource_metrics;
use crate::init_metrics_resource;
use s3lite_service_core::cmd::prepare_resource_metrics;
use crate::update_resource_metrics;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn metric_with_help(tele: &TeleState, name: &MetricName, help: &str) -> ResourceMetric {
    tele.resource_metrics_help_map.write().insert(name.clone(), help.to_string());
    ResourceMetric { name: name.clone(), labels: HashMap::from([("drive".to_string(), "d1".to_string())]), current: 4.0, avg: 2.456, max: 9.0, ..Default::default() }
}

#[test]
fn a_resource_with_an_average_and_a_maximum_becomes_three_gauges() {
    let app = app();
    let resource = metric_with_help(&app.tele, &READS_PER_SEC, "Reads per second on a drive");
    let metrics = prepare_resource_metrics(&app.tele, &resource, DRIVE_SUBSYSTEM, true);
    let summary: Vec<(String, f64, String)> = metrics.iter().map(|metric| (metric.description.name.to_string(), metric.value, metric.description.help.clone())).collect();
    assert_eq!(
        summary,
        [
            ("reads_per_sec".to_string(), 4.0, "Reads per second on a drive".to_string()),
            ("reads_per_sec_avg".to_string(), 2.46, "Reads per second on a drive (avg)".to_string()),
            ("reads_per_sec_max".to_string(), 9.0, "Reads per second on a drive (max)".to_string()),
        ]
    );
    assert!(metrics.iter().all(|metric| metric.variable_labels["drive"] == "d1" && metric.description.type_ == GAUGE_METRIC));
    assert!(metrics.iter().all(|metric| metric.description.namespace == NODE_METRIC_NAMESPACE && metric.description.subsystem == DRIVE_SUBSYSTEM));
}

#[test]
fn a_resource_without_average_and_maximum_is_one_gauge_and_without_help_has_none() {
    let app = app();
    let resource = ResourceMetric { name: Cow::Borrowed("unknown_resource"), current: 1.0, ..Default::default() };
    let metrics = prepare_resource_metrics(&app.tele, &resource, DRIVE_SUBSYSTEM, false);
    assert_eq!(metrics.len(), 1);
    assert_eq!(metrics[0].description.help, "");
    assert_eq!(get_resource_metric_description(MEM_SUBSYSTEM, TOTAL_METRIC, "Total".to_string()).namespace, NODE_METRIC_NAMESPACE);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_group_reports_the_recorded_resources_of_the_four_subsystems_and_only_those() {
    let app = app();
    update_resource_metrics(&app.tele, (DRIVE_SUBSYSTEM, USED_BYTES), 50.0, &HashMap::from([("drive".to_string(), "d1".to_string())]), false);
    update_resource_metrics(&app.tele, (CPU_SUBSYSTEM, CPU_IDLE), 60.0, &HashMap::new(), false);
    update_resource_metrics(&app.tele, (Cow::Borrowed("other"), Cow::Borrowed("ignored")), 1.0, &HashMap::new(), false);
    let metrics = get_resource_metrics(app).get_value().await;
    let mut names: Vec<String> = metrics.iter().map(|metric| format!("{}_{}", metric.description.subsystem, metric.description.name)).collect();
    names.sort();
    assert_eq!(names, ["cpu_avg_idle", "cpu_avg_idle_avg", "cpu_avg_idle_max", "drive_used_bytes"], "a drive has no average and no maximum");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resource_collector_serves_its_groups_without_peers_while_the_notification_system_is_down() {
    let app = app();
    init_metrics_resource(app);
    update_resource_metrics(&app.tele, (CPU_SUBSYSTEM, CPU_IDLE), 60.0, &HashMap::new(), false);
    *app.rt.local_node_name.write() = "node-2".to_string();
    let collector = app.tele.resource_collector.read().clone().expect("the collector the init built");
    let samples = prom::SampleSource::samples(&*collector).await;
    let idle = samples.iter().find(|sample| sample.name == "minio_node_cpu_avg_idle").expect("the idle share");
    assert_eq!(idle.value, 60.0);
    assert!(idle.labels.contains(&(SERVER_NAME.to_string(), "node-2".to_string())));
}
