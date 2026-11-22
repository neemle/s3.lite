//! The legacy storage metrics of a node without object layer, and the families of samples they are made of.

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::SampleFamily;
use crate::storage_metrics_prometheus;
#[test]
fn a_node_without_object_layer_reports_no_storage() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let mut samples = Vec::new();
    storage_metrics_prometheus(app, &mut samples);
    assert!(samples.is_empty());
}

#[test]
fn a_family_of_samples_is_named_by_its_namespace_subsystem_and_name_with_the_labels_of_the_family() {
    let family = SampleFamily::new("minio", "disks", "offline", "Offline drives").labelled(&["node"]);
    let gauge = family.gauge(2.0, &["a"]);
    let counter = family.counter(3.0, &["b"]);
    assert_eq!((gauge.name.as_str(), gauge.kind, gauge.value), ("minio_disks_offline", prom::Kind::Gauge, 2.0));
    assert_eq!((counter.kind, counter.help.as_str()), (prom::Kind::Counter, "Offline drives"));
    assert_eq!(counter.labels, [("node".to_string(), "b".to_string())]);
}
