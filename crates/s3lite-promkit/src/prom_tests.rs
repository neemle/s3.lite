//! The unit tests of s3lite-promkit: const samples, families, collectors, merge and the text exposition.
use crate::{encode_text, families, fq_name, merge, process_collector, Collector, Gather, Kind, MetricFamily, Registry, Sample, Shared, Unchecked, TEXT_CONTENT_TYPE};
use std::collections::HashMap;
use std::sync::Arc;

fn gauge(name: &str, help: &str, value: f64) -> Sample {
    Sample::new(name, help, Kind::Gauge, value)
}

fn counter(name: &str, help: &str, value: f64) -> Sample {
    Sample::new(name, help, Kind::Counter, value)
}

fn text(families: &[MetricFamily]) -> String {
    String::from_utf8(encode_text(families).unwrap()).unwrap()
}

#[test]
fn fq_name_skips_empty_parts() {
    assert_eq!(fq_name("srv", "", "up"), "srv_up");
    assert_eq!(fq_name("", "", "go_info"), "go_info");
    assert_eq!(fq_name("a", "b", "c"), "a_b_c");
}

#[test]
fn a_sample_collects_labels_from_names_values_and_a_map() {
    let sample = gauge("g", "G", 1.0).labels(&["a", "b"], &["1", "2", "extra"]).labels(&["c"], &["3"]);
    assert_eq!(sample.labels, [("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string()), ("c".to_string(), "3".to_string())]);
    let sample = gauge("g", "G", 1.0).const_labels(&HashMap::from([("zone".to_string(), "x".to_string())]));
    assert_eq!(sample.labels, [("zone".to_string(), "x".to_string())]);
    assert_eq!((sample.name.as_str(), sample.help.as_str(), sample.value, sample.kind), ("g", "G", 1.0, Kind::Gauge));
    assert!(format!("{:?}", sample.clone()).contains("zone"));
}

#[test]
fn validate_names_the_broken_rule() {
    assert!(counter("ok:name_1", "help", 1.0).labels(&["a", "b_c"], &["1", "2"]).validate().is_ok());
    assert_eq!(gauge("", "h", 1.0).validate().unwrap_err(), "invalid metric name \"\"");
    assert_eq!(gauge("1abc", "h", 1.0).validate().unwrap_err(), "invalid metric name \"1abc\"");
    assert_eq!(gauge("a-b", "h", 1.0).validate().unwrap_err(), "invalid metric name \"a-b\"");
    assert_eq!(gauge("a", "", 1.0).validate().unwrap_err(), "empty help string for a");
    let rule = "invalid or duplicate label name";
    assert_eq!(gauge("a", "h", 1.0).labels(&["x:y"], &["1"]).validate().unwrap_err(), format!("{rule} \"x:y\" in a"));
    assert_eq!(gauge("a", "h", 1.0).labels(&["__x"], &["1"]).validate().unwrap_err(), format!("{rule} \"__x\" in a"));
    assert_eq!(gauge("a", "h", 1.0).labels(&["x", "x"], &["1", "2"]).validate().unwrap_err(), format!("{rule} \"x\" in a"));
}

#[test]
fn families_group_by_name_sort_labels_and_drop_invalid_samples() {
    let batch = vec![
        gauge("b_total", "B", 2.0).labels(&["z", "a"], &["1", "2"]),
        counter("a_total", "A", 1.0),
        gauge("b_total", "ignored", 3.0).labels(&["a"], &["x"]),
        gauge("bad name", "dropped", 4.0),
    ];
    let grouped = families(batch);
    assert_eq!(grouped.len(), 2);
    assert_eq!(grouped[0].name(), "a_total");
    assert_eq!(grouped[1].help(), "B");
    let names: Vec<&str> = grouped[1].get_metric()[0].get_label().iter().map(crate::proto::LabelPair::name).collect();
    assert_eq!(names, ["a", "z"]);
    assert_eq!(grouped[1].get_metric().len(), 2);
    assert_eq!(
        text(&grouped),
        "# HELP a_total A\n# TYPE a_total counter\na_total 1\n# HELP b_total B\n# TYPE b_total gauge\nb_total{a=\"2\",z=\"1\"} 2\nb_total{a=\"x\"} 3\n"
    );
}

/// One source function for every `Unchecked::new` call: llvm-cov counts a generic function per instantiation.
fn live() -> Vec<Sample> {
    vec![gauge("live", "Live", 1.0)]
}

#[test]
fn an_unchecked_collector_yields_its_samples_on_every_scrape() {
    let collector = Unchecked::new("unchecked", "placeholder", live).unwrap();
    assert_eq!(collector.desc().len(), 1);
    assert_eq!(collector.collect()[0].name(), "live");
    let registry = Registry::new();
    registry.register(Box::new(collector)).unwrap();
    assert_eq!(Gather::gather(&registry)[0].name(), "live");
}

#[test]
fn an_unchecked_collector_needs_a_valid_placeholder_name() {
    assert!(Unchecked::new("", "placeholder", live).is_err());
}

#[test]
fn a_shared_collector_delegates_to_the_collector_behind_the_arc() {
    let inner = Arc::new(Unchecked::new("shared", "placeholder", live).unwrap());
    let shared = Shared(inner.clone());
    assert_eq!(shared.clone().desc().len(), 1);
    assert_eq!(shared.collect()[0].name(), "live");
    let registry = Registry::new();
    registry.register(Box::new(Shared(inner))).unwrap();
    assert_eq!(text(&Gather::gather(&registry)), "# HELP live Live\n# TYPE live gauge\nlive 1\n");
}

#[test]
fn merge_appends_metrics_of_equal_families_and_sorts_by_name() {
    let first = families(vec![counter("x_total", "X help", 1.0).labels(&["k"], &["v"])]);
    let second = families(vec![counter("x_total", "X help", 2.0).labels(&["k"], &["w"]), gauge("y", "Y", 3.5)]);
    let merged = merge(vec![second, first]);
    assert_eq!(
        text(&merged),
        "# HELP x_total X help\n# TYPE x_total counter\nx_total{k=\"w\"} 2\nx_total{k=\"v\"} 1\n# HELP y Y\n# TYPE y gauge\ny 3.5\n"
    );
    assert!(merge(Vec::new()).is_empty());
}

#[test]
fn encoding_a_family_without_metrics_fails() {
    assert!(encode_text(&[MetricFamily::default()]).is_err());
}

#[test]
fn the_content_type_names_the_text_format_version() {
    assert_eq!(TEXT_CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8");
}

#[test]
fn the_process_collector_reports_the_process_under_the_namespace() {
    let registry = Registry::new();
    registry.register(process_collector("probe")).unwrap();
    let names: Vec<String> = Gather::gather(&registry).iter().map(|family| family.name().to_string()).collect();
    assert!(names.contains(&"probe_process_open_fds".to_string()), "{names:?}");
}

#[test]
fn process_collectors_can_report_the_same_process_in_distinct_namespaces() {
    let registry = Registry::new();
    registry.register(process_collector("first")).unwrap();
    registry.register(process_collector("second")).unwrap();

    let families = Gather::gather(&registry);
    let start_times = ["first_process_start_time_seconds", "second_process_start_time_seconds"].map(|name| {
        let family = families.iter().find(|family| family.name() == name).unwrap();
        assert_eq!(family.get_metric().len(), 1);
        family.get_metric()[0].get_gauge().get_value()
    });
    assert!(start_times[0] > 0.0);
    assert_eq!(start_times[0], start_times[1]);
}
