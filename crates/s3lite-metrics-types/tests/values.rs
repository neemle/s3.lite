//! The values of the metric groups: what a drive sets, what a histogram sets and what is refused.

use std::collections::HashMap;
use std::sync::Arc;

use s3lite_admin_types::{Disk, DiskMetrics, TimedAction};
use s3lite_metrics_types::{
    CollectorPath, DRIVE_API_LATENCY_MICROS, DRIVE_AVAILABILITY_ERRORS_TOTAL, DRIVE_FREE_BYTES, DRIVE_FREE_INODES,
    DRIVE_HEALTH, DRIVE_HEALTH_HEALING, DRIVE_HEALTH_ONLINE, DRIVE_IO_ERRORS_TOTAL, DRIVE_PERC_UTIL, DRIVE_READS_AWAIT,
    DRIVE_READS_KB_PER_SEC, DRIVE_READS_PER_SEC, DRIVE_TIMEOUT_ERRORS_TOTAL, DRIVE_TOTAL_BYTES, DRIVE_TOTAL_INODES,
    DRIVE_USED_BYTES, DRIVE_USED_INODES, DRIVE_WAITING_IO, DRIVE_WRITES_AWAIT, DRIVE_WRITES_KB_PER_SEC,
    DRIVE_WRITES_PER_SEC, DriveIOStatMetrics, HistogramSelection, Loader, MetricDescriptor, MetricType, MetricV2,
    MetricValues, MetricsGroup, new_metric_values,
};

fn descriptor(name: &'static str, labels: &[&str]) -> MetricDescriptor {
    MetricDescriptor {
        name: name.into(),
        type_: MetricType::Gauge,
        help: "a metric".to_string(),
        variable_labels: labels.iter().map(ToString::to_string).collect(),
        label_set: None,
    }
}

fn values(descriptors: Vec<MetricDescriptor>) -> MetricValues {
    new_metric_values(descriptors.into_iter().map(|one| (one.name.clone(), one)).collect())
}

fn value_of(values: &MetricValues, name: &str) -> Vec<f64> {
    values
        .values
        .get(name)
        .into_iter()
        .flatten()
        .map(|one| one.value)
        .collect()
}

const PLAIN: [&str; 10] = [
    DRIVE_USED_BYTES,
    DRIVE_FREE_BYTES,
    DRIVE_TOTAL_BYTES,
    DRIVE_USED_INODES,
    DRIVE_FREE_INODES,
    DRIVE_TOTAL_INODES,
    DRIVE_TIMEOUT_ERRORS_TOTAL,
    DRIVE_IO_ERRORS_TOTAL,
    DRIVE_AVAILABILITY_ERRORS_TOTAL,
    DRIVE_WAITING_IO,
];
const HEALTH_AND_RATES: [&str; 8] = [
    DRIVE_HEALTH,
    DRIVE_READS_PER_SEC,
    DRIVE_READS_KB_PER_SEC,
    DRIVE_READS_AWAIT,
    DRIVE_WRITES_PER_SEC,
    DRIVE_WRITES_KB_PER_SEC,
    DRIVE_WRITES_AWAIT,
    DRIVE_PERC_UTIL,
];

fn drive_values() -> MetricValues {
    let mut all: Vec<MetricDescriptor> = PLAIN
        .iter()
        .chain(&HEALTH_AND_RATES)
        .map(|name| descriptor(name, &["drive"]))
        .collect();
    all.push(descriptor(DRIVE_API_LATENCY_MICROS, &["drive", "api"]));
    values(all)
}

#[test]
fn a_drive_sets_its_space_health_and_errors() {
    let mut set = drive_values();
    let latency = TimedAction {
        count: 2,
        acc_time: 4_000_000,
        ..Default::default()
    };
    let metrics = DiskMetrics {
        total_errors_timeout: 1,
        total_errors_availability: 3,
        last_minute: HashMap::from([("ReadFile".to_string(), latency)]),
        ..Default::default()
    };
    let drive = Disk {
        used_space: 5,
        state: "ok".to_string(),
        metrics: Some(metrics),
        ..Default::default()
    };
    set.set_drive_basic_metrics(&drive, &["drive", "d1"]);
    set.set_drive_api_metrics(&drive, &["drive", "d1"]);
    assert_eq!(value_of(&set, DRIVE_USED_BYTES), [5.0]);
    assert_eq!(value_of(&set, DRIVE_HEALTH), [DRIVE_HEALTH_ONLINE]);
    assert_eq!(value_of(&set, DRIVE_IO_ERRORS_TOTAL), [2.0]);
    assert_eq!(value_of(&set, DRIVE_API_LATENCY_MICROS), [2000.0]);
}

#[test]
fn a_healing_drive_says_so_and_an_offline_one_adds_no_health() {
    let healing = Disk {
        healing: true,
        ..Default::default()
    };
    let gone = Disk::default();
    let mut set = drive_values();
    set.set_drive_basic_metrics(&healing, &["drive", "d2"]);
    set.set_drive_basic_metrics(&gone, &["drive", "d3"]);
    set.set_drive_api_metrics(&gone, &["drive", "d3"]);
    // a value of zero makes no series: the offline drive adds none
    assert_eq!(value_of(&set, DRIVE_HEALTH), [DRIVE_HEALTH_HEALING]);
    assert!(value_of(&set, DRIVE_API_LATENCY_MICROS).is_empty());
}

#[test]
fn the_rates_of_a_drive_have_waiting_times_only_when_it_works() {
    let busy = DriveIOStatMetrics {
        reads_per_sec: 1.0,
        reads_await: 2.0,
        writes_per_sec: 3.0,
        writes_await: 4.0,
        ..Default::default()
    };
    let mut set = drive_values();
    set.set_drive_io_stat_metrics(&busy, &["drive", "d1"]);
    assert_eq!(
        (value_of(&set, DRIVE_READS_AWAIT), value_of(&set, DRIVE_WRITES_AWAIT)),
        (vec![2.0], vec![4.0])
    );
    let idle = DriveIOStatMetrics {
        reads_await: 2.0,
        writes_await: 4.0,
        ..Default::default()
    };
    let mut set = drive_values();
    set.set_drive_io_stat_metrics(&idle, &["drive", "d1"]);
    assert!(value_of(&set, DRIVE_READS_AWAIT).is_empty() && value_of(&set, DRIVE_WRITES_AWAIT).is_empty());
}

fn histogram(label: &str, observed: &[&str]) -> s3lite_promkit::HistogramVec {
    let options = s3lite_promkit::HistogramOpts::new("seconds", "Seconds").buckets(vec![1.0]);
    let histogram = s3lite_promkit::HistogramVec::new(options, &[label]).expect("a histogram");
    for value in observed {
        histogram.with_label_values(&[value]).observe(0.5);
    }
    histogram
}

#[test]
fn a_histogram_sets_its_points_renamed_filtered_and_labelled() {
    let mut set = values(vec![descriptor("points", &["name", "le", "node"])]);
    let rename = HashMap::from([("bucket".to_string(), "name".to_string())]);
    let selection = HistogramSelection {
        rename_labels: &rename,
        bucket_filter: &["kept".to_string()],
        extra_labels: &["node", "n1"],
    };
    set.set_histogram("points", &histogram("bucket", &["kept", "left"]), &selection);
    let samples = &set.values["points"];
    assert!(!samples.is_empty());
    assert!(
        samples
            .iter()
            .all(|one| one.labels["name"] == "kept" && one.labels["node"] == "n1")
    );
    let extra = HashMap::from([("zone".to_string(), "a".to_string())]);
    assert_eq!(set.to_prom_metrics("s3lite_test", &extra).len(), samples.len());
}

#[test]
#[should_panic(expected = "metric has no description: unknown")]
fn a_value_without_a_description_is_refused() {
    values(vec![]).set("unknown", 1.0, &[]);
}

#[test]
#[should_panic(expected = "metric has no description: unknown")]
fn a_histogram_without_a_description_is_refused() {
    let none = HashMap::new();
    let selection = HistogramSelection {
        rename_labels: &none,
        bucket_filter: &[],
        extra_labels: &[],
    };
    values(vec![]).set_histogram("unknown", &histogram("api", &[]), &selection);
}

#[test]
fn the_label_set_of_a_descriptor_is_kept() {
    let mut one = descriptor("labelled", &["a", "a", "b"]);
    assert_eq!(one.get_label_set().len(), 2);
    assert_eq!(one.get_label_set().len(), 2);
}

#[test]
#[should_panic(expected = "name value pairs")]
fn the_extra_labels_of_a_group_come_in_pairs() {
    let loader = Loader::Plain(Arc::new(|_, _, _| Ok(())));
    let mut group = MetricsGroup::new(CollectorPath("/test"), vec![descriptor("one", &[])], loader);
    group.add_extra_labels(&["zone", "a"]);
    assert_eq!(group.describe().len(), 1);
    group.add_extra_labels(&["alone"]);
}

#[test]
fn a_copied_metric_holds_the_same_values() {
    let metric = MetricV2 {
        value: 2.0,
        static_labels: HashMap::from([("a".into(), "1".to_string())]),
        variable_labels: HashMap::from([("b".into(), "2".to_string())]),
        histogram: HashMap::from([("c".into(), 3)]),
        ..Default::default()
    };
    let copy = metric.clone_();
    assert_eq!(
        (copy.value, &copy.static_labels, &copy.variable_labels, &copy.histogram),
        (
            metric.value,
            &metric.static_labels,
            &metric.variable_labels,
            &metric.histogram
        )
    );
}
