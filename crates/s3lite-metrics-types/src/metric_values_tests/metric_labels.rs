use super::*;

#[test]
fn metric_values_keep_label_contracts_and_render_prometheus_samples() {
    let mut descriptor = MetricDescriptor {
        name: "drive_bytes".into(),
        type_: MetricType::Gauge,
        help: "bytes on a drive".into(),
        variable_labels: vec!["drive".into()],
        ..Default::default()
    };
    assert!(descriptor.get_label_set().contains("drive"));
    let mut values = new_metric_values(HashMap::from([("drive_bytes".into(), descriptor)]));
    values.set("drive_bytes", 32.0, &["drive", "d1"]);
    values.set("drive_bytes", 0.0, &["drive", "d2"]);
    let samples = values.to_prom_metrics("s3lite_disk", &HashMap::from([("node".into(), "n1".into())]));
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].value, 32.0);
    assert!(samples[0].labels.contains(&("drive".into(), "d1".into())));
    assert!(samples[0].labels.contains(&("node".into(), "n1".into())));
    assert_eq!(
        CollectorPath("/drive-metrics/read").metric_prefix(),
        "s3lite_drive_metrics_read"
    );
    assert!(CollectorPath("/drive-metrics/read").is_descendant_of("/drive-metrics"));
    assert!(!CollectorPath("/drives").is_descendant_of("/drive"));

    let empty_selection = HistogramSelection {
        rename_labels: &HashMap::new(),
        bucket_filter: &[],
        extra_labels: &[],
    };
    assert!(empty_selection.bucket_filter.is_empty());
}

#[test]
fn drive_samples_apply_health_labels_and_skip_zero_rate_awaits() {
    let names = [
        crate::DRIVE_USED_BYTES,
        crate::DRIVE_FREE_BYTES,
        crate::DRIVE_TOTAL_BYTES,
        crate::DRIVE_USED_INODES,
        crate::DRIVE_FREE_INODES,
        crate::DRIVE_TOTAL_INODES,
        crate::DRIVE_HEALTH,
        crate::DRIVE_READS_PER_SEC,
        crate::DRIVE_READS_KB_PER_SEC,
        crate::DRIVE_READS_AWAIT,
        crate::DRIVE_WRITES_PER_SEC,
        crate::DRIVE_WRITES_KB_PER_SEC,
        crate::DRIVE_WRITES_AWAIT,
        crate::DRIVE_PERC_UTIL,
        crate::DRIVE_TIMEOUT_ERRORS_TOTAL,
        crate::DRIVE_IO_ERRORS_TOTAL,
        crate::DRIVE_AVAILABILITY_ERRORS_TOTAL,
        crate::DRIVE_WAITING_IO,
        crate::DRIVE_API_LATENCY_MICROS,
    ];
    let descriptors = names
        .into_iter()
        .map(|name| {
            let variable_labels = if name == crate::DRIVE_API_LATENCY_MICROS {
                vec!["drive".into(), "api".into()]
            } else {
                vec!["drive".into()]
            };
            (
                name.into(),
                MetricDescriptor {
                    name: name.into(),
                    variable_labels,
                    ..Default::default()
                },
            )
        })
        .collect();
    let mut values = new_metric_values(descriptors);
    let drive = s3lite_admin_types::Disk {
        state: "failed".into(),
        total_space: 100,
        used_space: 40,
        available_space: 60,
        used_inodes: 2,
        free_inodes: 8,
        ..Default::default()
    };
    values.set_drive_basic_metrics(&drive, &["drive", "d1"]);
    values.set_drive_io_stat_metrics(
        &DriveIOStatMetrics {
            reads_per_sec: 0.0,
            reads_await: 99.0,
            writes_per_sec: 2.0,
            writes_await: 3.5,
            perc_util: 12.0,
            ..Default::default()
        },
        &["drive", "d1"],
    );
    values.set_drive_api_metrics(&s3lite_admin_types::Disk::default(), &["drive", "d1"]);
    assert!(
        values.values[crate::DRIVE_HEALTH].is_empty(),
        "offline is the zero-valued gauge and is omitted"
    );
    let healing = s3lite_admin_types::Disk {
        healing: true,
        ..drive.clone()
    };
    values.set_drive_basic_metrics(&healing, &["drive", "d1"]);
    assert_eq!(
        values.values[crate::DRIVE_HEALTH].last().unwrap().value,
        crate::DRIVE_HEALTH_HEALING
    );
    let online = s3lite_admin_types::Disk {
        state: "ok".into(),
        ..drive
    };
    values.set_drive_basic_metrics(&online, &["drive", "d1"]);
    assert_eq!(
        values.values[crate::DRIVE_HEALTH].last().unwrap().value,
        crate::DRIVE_HEALTH_ONLINE
    );
    let with_metrics = s3lite_admin_types::Disk {
        metrics: Some(s3lite_admin_types::DiskMetrics {
            total_errors_timeout: 1,
            total_errors_availability: 3,
            total_waiting: 2,
            last_minute: HashMap::from([(
                "GetObject".into(),
                s3lite_admin_types::TimedAction {
                    count: 2,
                    acc_time: 2_000_000,
                    ..Default::default()
                },
            )]),
            ..Default::default()
        }),
        ..Default::default()
    };
    values.set_drive_api_metrics(&with_metrics, &["drive", "d1"]);
    assert_eq!(values.values[crate::DRIVE_IO_ERRORS_TOTAL].last().unwrap().value, 2.0);
    assert_eq!(
        values.values[crate::DRIVE_API_LATENCY_MICROS].last().unwrap().value,
        1000.0
    );
    assert_eq!(values.values[crate::DRIVE_TOTAL_INODES].last().unwrap().value, 10.0);
    assert!(!values.values.contains_key(crate::DRIVE_READS_AWAIT));
    assert_eq!(values.values[crate::DRIVE_WRITES_AWAIT].last().unwrap().value, 3.5);

    values.set_drive_io_stat_metrics(
        &DriveIOStatMetrics {
            reads_per_sec: 4.0,
            reads_await: 2.5,
            writes_per_sec: 0.0,
            writes_await: 99.0,
            ..Default::default()
        },
        &["drive", "d2"],
    );
    let reads = &values.values[crate::DRIVE_READS_AWAIT];
    assert_eq!(reads.len(), 1);
    assert_eq!((reads[0].labels["drive"].as_str(), reads[0].value), ("d2", 2.5));
    assert_eq!(values.values[crate::DRIVE_WRITES_AWAIT].len(), 1);
}

#[test]
fn histogram_conversion_filters_buckets_and_adds_the_declared_labels() {
    let descriptor = MetricDescriptor {
        name: "latency".into(),
        type_: MetricType::Counter,
        help: "Latency observations".into(),
        variable_labels: vec!["api".into(), "bucket".into(), "le".into(), "type".into()],
        ..Default::default()
    };
    let mut values = new_metric_values(HashMap::from([("latency".into(), descriptor)]));
    let histogram = s3lite_promkit::HistogramVec::new(
        s3lite_promkit::HistogramOpts::new("latency_seconds", "Latency").buckets(vec![1.0, 2.0]),
        &["api", "bucket"],
    )
    .unwrap();
    histogram.with_label_values(&["get", "alpha"]).observe(0.5);
    histogram.with_label_values(&["put", "beta"]).observe(3.0);
    let rename = HashMap::new();
    values.set_histogram(
        "latency",
        &histogram,
        &HistogramSelection {
            rename_labels: &rename,
            bucket_filter: &["beta".into()],
            extra_labels: &["type", "s3"],
        },
    );
    assert!(values.values["latency"].iter().all(|v| v.labels["bucket"] == "beta"));
    assert!(
        values.values["latency"]
            .iter()
            .any(|v| v.labels.get("type").is_some_and(|x| x == "s3"))
    );
}
