use crate::{CollectorPath, DriveIOStatMetrics, HistogramSelection, MetricDescriptor, MetricType, new_metric_values};
use std::collections::HashMap;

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

#[test]
fn v2_metric_codecs_round_trip_all_fields_and_keep_their_prefix_suffix_and_truncation_error() {
    use crate::{MetricDescription, MetricV2, MetricsGroupOpts, MetricsGroupV2};

    let description = MetricDescription::new(
        "namespace".into(),
        "subsystem".into(),
        "metric".into(),
        "help text",
        "counterMetric".into(),
    );
    let mut encoded = description.marshal_msg(b"p".to_vec()).unwrap();
    assert_eq!(encoded.len(), description.encode_msg(Vec::new()).len() + 1);
    assert_eq!(encoded[0], b'p');
    encoded.extend_from_slice(b"tail");
    let mut decoded = MetricDescription::default();
    assert_eq!(decoded.unmarshal_msg(&encoded[1..]).unwrap(), b"tail");
    assert_eq!(decoded.namespace, description.namespace);
    assert_eq!(decoded.subsystem, description.subsystem);
    assert_eq!(decoded.name, description.name);
    assert_eq!(decoded.help, description.help);
    assert_eq!(decoded.type_, description.type_);
    assert!(MetricDescription::default().unmarshal_msg(&[0x81]).is_err());

    let metric = MetricV2 {
        description: description.clone(),
        static_labels: HashMap::from([("site".into(), "local".into())]),
        value: 1.25,
        variable_labels: HashMap::from([("api".into(), "GetObject".into()), ("bucket".into(), "b".into())]),
        histogram_bucket_label: "le".into(),
        histogram: HashMap::from([("1.000".into(), 2), ("+Inf".into(), 3)]),
    };
    let wire = metric.marshal_msg(Vec::new()).unwrap();
    assert_eq!(wire.len(), metric.encode_msg(Vec::new()).len());
    assert!(!wire.is_empty());
    let mut decoded = MetricV2::default();
    assert!(decoded.unmarshal_msg(&wire).unwrap().is_empty());
    assert_eq!(decoded.description.name, "metric");
    assert_eq!(decoded.value, 1.25);
    assert_eq!(decoded.static_labels["site"], "local");
    assert_eq!(decoded.variable_labels["api"], "GetObject");
    assert_eq!(decoded.variable_labels["bucket"], "b");
    assert_eq!(decoded.histogram_bucket_label, "le");
    assert_eq!(decoded.histogram["1.000"], 2);
    assert_eq!(decoded.histogram["+Inf"], 3);

    let options = MetricsGroupOpts {
        depend_global_object_api: true,
        depend_global_auth_n_plugin: true,
        depend_global_site_replication_sys: true,
        depend_global_notification_sys: true,
        depend_global_kms: true,
        bucket_only: true,
        depend_global_lambda_target_list: true,
        depend_global_iam_sys: true,
        depend_global_lock_server: true,
        depend_global_is_dist_erasure: true,
        depend_global_background_heal_state: true,
        depend_bucket_target_sys: true,
    };
    let mut options_out = MetricsGroupOpts::default();
    let options_wire = options.marshal_msg(Vec::new()).unwrap();
    assert_eq!(options_wire.len(), options.encode_msg(Vec::new()).len());
    assert!(options_out.unmarshal_msg(&options_wire).unwrap().is_empty());
    assert!(options_out.depend_global_object_api && options_out.depend_global_auth_n_plugin);
    assert!(options_out.depend_global_site_replication_sys && options_out.depend_global_notification_sys);
    assert!(options_out.depend_global_kms && options_out.bucket_only && options_out.depend_global_lambda_target_list);
    assert!(
        options_out.depend_global_iam_sys
            && options_out.depend_global_lock_server
            && options_out.depend_global_is_dist_erasure
    );
    assert!(options_out.depend_global_background_heal_state && options_out.depend_bucket_target_sys);

    let group = MetricsGroupV2 {
        cache_interval: std::time::Duration::from_secs(3),
        metrics_group_opts: options,
        ..Default::default()
    };
    let mut group_out = MetricsGroupV2::default();
    let group_wire = group.marshal_msg(Vec::new()).unwrap();
    assert_eq!(group_wire.len(), group.encode_msg(Vec::new()).len());
    assert!(group_out.unmarshal_msg(&group_wire).unwrap().is_empty());
    assert_eq!(group_out.cache_interval, group.cache_interval);
    assert!(group_out.metrics_cache.is_none());
    assert!(group_out.metrics_group_opts.depend_bucket_target_sys);
}

#[test]
fn last_day_stats_roll_forward_across_midnight_and_merge_live_hours() {
    use crate::LastDayTierStats;
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::usage_cache::TierStats;

    let at = |seconds| Timestamp::from_unix(seconds, 0).unwrap();
    let stat = |size| TierStats { total_size: size, num_versions: 1, num_objects: 1 };
    let mut day = LastDayTierStats { updated_at: at(84_600), ..Default::default() };
    day.bins[0] = stat(1);
    day.bins[22] = stat(22);
    day.bins[23] = stat(23);
    day.forward_to(at(86_400));
    assert_eq!(day.updated_at, at(84_600), "a half-hour step does not advance the window");
    day.forward_to(at(88_200));
    assert_eq!(day.bins[0].total_size, 0);
    assert_eq!(day.bins[22].total_size, 22);
    assert_eq!(day.bins[23].total_size, 23);
    day.forward_to(at(174_600));
    assert!(day.bins.iter().all(|bin| bin.total_size == 0));

    let old = LastDayTierStats { updated_at: at(88_200), bins: std::array::from_fn(|_| stat(0)) };
    let new = LastDayTierStats { updated_at: at(91_800), bins: std::array::from_fn(|_| stat(0)) };
    let mut older = old;
    older.bins[0] = stat(2);
    older.bins[1] = stat(3);
    let mut newer = new;
    newer.bins[0] = stat(5);
    newer.bins[1] = stat(7);
    let merged = older.merge(newer.clone());
    assert_eq!(merged.bins[0].total_size, 7);
    assert_eq!(merged.bins[1].total_size, 7);
    assert_eq!(newer.merge(older).updated_at, at(91_800));
}

#[test]
fn daily_tier_stats_merge_only_live_bins_and_project_known_tiers() {
    use crate::{DailyAllTierStats, LastDayTierStats};
    use s3lite_admin_types::{TierInfo, TierStats as AdminTierStats};
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::usage_cache::TierStats;

    let morning = Timestamp::from_secs_nanos(86_400, 0);
    let next_hour = Timestamp::from_secs_nanos(90_000, 0);
    let mut old = LastDayTierStats { updated_at: morning, ..Default::default() };
    old.bins[0] = TierStats { total_size: 11, num_versions: 2, num_objects: 1 };
    old.bins[1] = TierStats { total_size: 99, num_versions: 9, num_objects: 9 };
    let mut next = LastDayTierStats { updated_at: next_hour, ..Default::default() };
    next.bins[0] = TierStats { total_size: 7, num_versions: 1, num_objects: 1 };
    next.bins[1] = TierStats { total_size: 3, num_versions: 1, num_objects: 1 };
    let mut all = DailyAllTierStats::default();
    all.insert("COLD".into(), old);
    all.merge(&DailyAllTierStats(HashMap::from([("COLD".into(), next.clone()), ("WARM".into(), next)])));
    assert_eq!(all.len(), 2);
    assert_eq!(all["COLD"].updated_at, next_hour);
    assert_eq!(all["COLD"].bins[0].total_size, 18);
    assert_eq!(all["COLD"].bins[1].total_size, 3);
    assert_eq!(all["WARM"].bins[0].total_size, 7);

    let mut unknown = TierInfo { name: "OTHER".into(), ..Default::default() };
    unknown.daily_stats.bins[0].total_size = 123;
    let cold = TierInfo { name: "COLD".into(), type_: "azure".into(), ..Default::default() };
    let projected = all.add_to_tier_info(vec![unknown.clone(), cold]);
    assert_eq!(projected[0], unknown);
    assert_eq!(projected[1].type_, "azure");
    assert_eq!(projected[1].daily_stats.updated_at, next_hour);
    assert_eq!(projected[1].daily_stats.bins[0], AdminTierStats { total_size: 18, num_versions: 3, num_objects: 2 });
    assert_eq!(projected[1].daily_stats.bins[1], AdminTierStats { total_size: 3, num_versions: 1, num_objects: 1 });
}

#[test]
fn daily_tier_stats_codec_replaces_the_map_and_rejects_wrong_bin_counts() {
    use crate::{DailyAllTierStats, LastDayTierStats};
    use s3lite_grid::internal::grid::RoundTripper;
    use s3lite_msgp as msgp;
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::usage_cache::TierStats;

    let mut day = LastDayTierStats { updated_at: Timestamp::from_secs_nanos(1_700_000_000, 17), ..Default::default() };
    day.bins[23] = TierStats { total_size: 4096, num_versions: 2, num_objects: 1 };
    let daily = DailyAllTierStats(HashMap::from([("COLD".into(), day.clone())]));
    let mut framed = RoundTripper::marshal_msg(&daily, b"header".to_vec()).unwrap();
    assert_eq!(&framed[..6], b"header");
    let end = framed.len();
    framed.extend_from_slice(b"tail");
    let mut decoded = DailyAllTierStats(HashMap::from([("STALE".into(), LastDayTierStats::default())]));
    assert_eq!(RoundTripper::unmarshal_msg(&mut decoded, &framed[6..]).unwrap(), b"tail");
    assert_eq!(decoded.len(), 1);
    assert!(!decoded.contains_key("STALE"));
    let back = &decoded["COLD"];
    assert_eq!(back.updated_at, day.updated_at);
    assert_eq!((back.bins[23].total_size, back.bins[23].num_versions, back.bins[23].num_objects), (4096, 2, 1));
    assert_eq!(back.bins[0].total_size, 0);
    assert_eq!(RoundTripper::msgsize(&daily), 0);
    assert!(DailyAllTierStats::default().unmarshal_msg(&framed[6..end - 1]).is_err());

    let bins_key = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Bins");
    let mut invalid = msgp::append_array_header(bins_key, 23);
    for _ in 0..23 {
        invalid = TierStats::default().marshal_msg(invalid);
    }
    let error = LastDayTierStats::default().unmarshal_msg(&invalid).unwrap_err();
    assert!(error.to_string().contains("Bins"));
    let count = error.chain().find_map(|cause| cause.downcast_ref::<msgp::ArrayError>());
    assert_eq!(count, Some(&msgp::ArrayError { wanted: 24, got: 23 }));
}

#[test]
fn metrics_group_describes_plain_and_bucket_scopes_without_loading() {
    use crate::{CollectorPath, Loader, MetricDescriptor, MetricsGroup};
    use std::sync::Arc;

    let descriptor = MetricDescriptor { name: "requests".into(), help: "Requests".into(), ..Default::default() };
    let loader = Loader::Plain(Arc::new(|_, _, _| Ok(())));
    let mut plain = MetricsGroup::new(CollectorPath("/buckets"), vec![descriptor.clone()], loader);
    plain.add_extra_labels(&["cluster", "local"]);
    assert!(!plain.is_bucket_metrics_group());
    assert_eq!(plain.metric_fqn("requests"), "s3lite_buckets_requests");
    assert_eq!(plain.metric_fqn("unknown"), "");
    let described = plain.describe();
    assert_eq!(described.len(), 1);
    assert_eq!(described[0].fq_name, "s3lite_buckets_requests");
    assert_eq!(described[0].const_label_pairs[0].value(), "local");

    let bucket = Loader::Bucket(Arc::new(|_, _, _, _| Ok(())));
    assert!(MetricsGroup::new(CollectorPath("/bucket"), vec![descriptor], bucket).is_bucket_metrics_group());
}

#[test]
fn metrics_group_registers_stable_descriptors_and_releases_bucket_selection() {
    use crate::{Loader, MetricsCache, MetricsGroup};
    use s3lite_kernel::domain::kernel::cachevalue;
    use s3lite_promkit::Collector;
    use std::sync::Arc;

    let descriptor = MetricDescriptor {
        name: "count".into(),
        help: "Objects in a bucket".into(),
        variable_labels: vec!["bucket".into()],
        ..Default::default()
    };
    let loader = Loader::Bucket(Arc::new(|_, _, _, _| panic!("registration must not run the loader")));
    let mut group = MetricsGroup::new(CollectorPath("/buckets"), vec![descriptor], loader);
    group.add_extra_labels(&["cluster", "first", "region", "west", "cluster", "local"]);
    let cache = Arc::new(MetricsCache {
        data_usage_info: cachevalue::new(),
        eset_health_result: cachevalue::new(),
        drive_metrics: cachevalue::new(),
        memory_metrics: cachevalue::new(),
        cpu_metrics: cachevalue::new(),
        cluster_drive_metrics: cachevalue::new(),
        nodes_up_down: cachevalue::new(),
    });
    group.set_cache(cache.clone());
    assert!(Arc::ptr_eq(group.cache.as_ref().unwrap(), &cache));
    let first = group.desc();
    let second = group.desc();
    assert_eq!(first.len(), 1);
    assert!(std::ptr::eq(first[0], second[0]));
    assert_eq!(first[0].fq_name, "s3lite_buckets_count");
    assert_eq!(first[0].variable_labels, ["bucket"]);
    assert!(first[0].const_label_pairs.iter().any(|label| label.name() == "cluster" && label.value() == "local"));

    let unlock = group.lock_and_set_buckets(vec!["first".into(), "second".into()]);
    assert!(group.buckets_lock.try_lock().is_none());
    assert_eq!(group.buckets.read().as_slice(), ["first", "second"]);
    unlock();
    let unlock = group.lock_and_set_buckets(vec!["third".into()]);
    assert_eq!(group.buckets.read().as_slice(), ["third"]);
    unlock();
    assert!(group.buckets_lock.try_lock().is_some());
}

fn assert_panics_with(f: impl FnOnce(), fragment: &str) {
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("input must be rejected");
    let message = panic.downcast_ref::<String>().map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .expect("a textual assertion error");
    assert!(message.contains(fragment), "{message}");
}

#[test]
fn metrics_reject_unknown_descriptors_and_malformed_labels_before_recording() {
    use crate::{Loader, MetricsGroup};
    use std::sync::Arc;

    let loader = || Loader::Plain(Arc::new(|_, _, _| panic!("invalid groups must not load values")));
    assert_panics_with(
        || drop(MetricsGroup::new(CollectorPath("/buckets"), vec![], loader())),
        "Descriptors must be set",
    );
    let descriptor = MetricDescriptor {
        name: "count".into(),
        variable_labels: vec!["bucket".into()],
        ..Default::default()
    };
    let mut group = MetricsGroup::new(CollectorPath("/buckets"), vec![descriptor.clone()], loader());
    assert_panics_with(|| group.add_extra_labels(&["cluster"]), "ordered list of name value pairs");
    assert!(group.extra_labels.is_empty());
    assert_panics_with(|| drop(group.collect_samples()), "metrics cache not set");
    assert!(CollectorPath("/buckets").is_descendant_of("/buckets"));
    assert!(!CollectorPath("/buckets").is_descendant_of("/buckets/usage"));
    assert!(CollectorPath("/buckets/usage").is_descendant_of("/buckets/"));

    let mut values = new_metric_values(HashMap::from([("count".into(), descriptor)]));
    assert_panics_with(|| values.set("missing", 1.0, &[]), "metric has no description: missing");
    assert_panics_with(|| values.set("count", 1.0, &["bucket"]), "ordered key-value pairs");
    assert_panics_with(|| values.set("count", 1.0, &["node", "local"]), "invalid label: node");
    assert_panics_with(|| values.set("count", 1.0, &[]), "not all labels were given values");
    assert!(values.values.is_empty());
}

#[test]
fn histogram_samples_rename_labels_and_omit_empty_buckets() {
    let descriptor = MetricDescriptor {
        name: "latency".into(),
        variable_labels: vec!["operation".into(), "upper".into()],
        ..Default::default()
    };
    let mut values = new_metric_values(HashMap::from([("latency".into(), descriptor)]));
    let histogram = s3lite_promkit::HistogramVec::new(
        s3lite_promkit::HistogramOpts::new("requests", "Requests").buckets(vec![0.1, 1.0]),
        &["api"],
    ).unwrap();
    histogram.with_label_values(&["GET"]).observe(0.5);
    let renamed = HashMap::from([("api".into(), "operation".into()), ("le".into(), "upper".into())]);
    let selection = HistogramSelection { rename_labels: &renamed, bucket_filter: &[], extra_labels: &[] };
    assert_panics_with(|| values.set_histogram("missing", &histogram, &selection), "metric has no description: missing");
    values.set_histogram("latency", &histogram, &selection);
    let samples = &values.values["latency"];
    assert_eq!(samples.len(), 2);
    assert!(samples.iter().all(|sample| sample.labels["operation"] == "GET" && sample.value == 1.0));
    assert_eq!(samples.iter().map(|sample| sample.labels["upper"].as_str()).collect::<Vec<_>>(), ["1.000", "+Inf"]);
}

#[tokio::test]
async fn v2_metrics_skip_unavailable_dependencies_and_return_independent_cached_samples() {
    use crate::{MetricDescription, MetricV2, MetricsDependencies, MetricsGroupOpts, MetricsGroupV2};
    use s3lite_kernel::domain::kernel::cachevalue;
    use std::sync::Arc;
    use std::time::Duration;

    struct Unavailable;
    impl MetricsDependencies for Unavailable {
        fn dependencies_are_up(&self, options: &MetricsGroupOpts) -> bool {
            assert!(options.depend_global_object_api);
            false
        }
    }
    static UNAVAILABLE: Unavailable = Unavailable;
    let mut blocked = MetricsGroupV2 {
        cache_interval: Duration::from_secs(3600),
        metrics_group_opts: MetricsGroupOpts { depend_global_object_api: true, ..Default::default() },
        ..Default::default()
    };
    blocked.register_read(&UNAVAILABLE, |_| async { panic!("unavailable services must not be read") });
    assert!(blocked.get_value().await.is_empty());

    let description = MetricDescription { name: "latency".into(), ..Default::default() };
    let mut latency = MetricV2::histogram(description, "le", HashMap::from([("1.000".into(), 2)]))
        .labelled([("operation", "get".into())]);
    latency.static_labels.insert("zone".into(), "local".into());
    let count = MetricV2::of(MetricDescription { name: "requests".into(), ..Default::default() }, 17.0);
    let group = MetricsGroupV2 {
        metrics_cache: Some(cachevalue::new_from_func(
            Duration::from_secs(3600),
            cachevalue::Opts::default(),
            Arc::new(move || Ok(vec![latency.clone(), count.clone()])),
        )),
        ..Default::default()
    };
    let mut samples = group.get_value().await;
    assert_eq!(samples[0].histogram_bucket_label, "le");
    assert_eq!(samples[1].value, 17.0);
    samples[0].static_labels.clear();
    samples[0].variable_labels.clear();
    samples[0].histogram.clear();
    let cached = group.get_value().await;
    assert_eq!(cached[0].static_labels["zone"], "local");
    assert_eq!(cached[0].variable_labels["operation"], "get");
    assert_eq!(cached[0].histogram["1.000"], 2);
}

#[test]
fn scanner_tracks_paths_and_copies_cycle_state_between_updates() {
    use crate::ScannerMetrics;
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::usage_cache::CurrentScannerCycle;

    let mut bed = s3lite_host_ports::HostBed::new();
    bed.node.local_node_name = "node".to_string();
    let metrics = ScannerMetrics::default();
    let (update_alpha, finish_alpha) = metrics.current_path_updater("drive-a", "first/key");
    let (_, finish_beta) = metrics.current_path_updater("drive-b", "second/key");
    assert_eq!(metrics.active_drives(), 2);
    update_alpha("moved/key");
    let mut paths = metrics.get_current_paths(bed.ports());
    paths.sort();
    assert_eq!(paths, ["node/drive-a/moved/key", "node/drive-b/second/key"]);
    finish_alpha();
    assert_eq!(metrics.active_drives(), 1);
    assert_eq!(metrics.get_current_paths(bed.ports()), ["node/drive-b/second/key"]);
    finish_beta();
    assert!(metrics.get_current_paths(bed.ports()).is_empty());

    assert!(metrics.get_cycle().is_none());
    let mut cycle = CurrentScannerCycle {
        current: 3,
        next: 4,
        started: Timestamp::from_secs_nanos(1000, 0),
        cycle_completed: vec![Timestamp::from_secs_nanos(999, 0)],
    };
    metrics.set_cycle(Some(&cycle));
    cycle.current = 5;
    cycle.cycle_completed.clear();
    let mut snapshot = metrics.get_cycle().unwrap();
    assert_eq!((snapshot.current, snapshot.next), (3, 4));
    assert_eq!(snapshot.started, Timestamp::from_secs_nanos(1000, 0));
    assert_eq!(snapshot.cycle_completed, [Timestamp::from_secs_nanos(999, 0)]);
    snapshot.current = 6;
    assert_eq!(metrics.get_cycle().unwrap().current, 3);
    metrics.set_cycle(None);
    assert!(metrics.get_cycle().is_none());
}

#[test]
fn scanner_counters_filter_unused_operations_and_invalid_actions() {
    use crate::{ScannerMetric::*, ScannerMetrics};
    use s3lite_bucket_rules::internal::bucket::lifecycle;
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::{Duration, UNIX_EPOCH};

    let metrics = ScannerMetrics::default();
    metrics.operations[ScannerMetricReadMetadata as usize].store(7, SeqCst);
    metrics.inc_time(ScannerMetricScanCycle, Duration::from_millis(5));
    assert_eq!(metrics.lifetime(ScannerMetricReadMetadata), 7);
    assert_eq!(metrics.lifetime(ScannerMetricScanCycle), 1);
    assert_eq!(metrics.lifetime(ScannerMetricLast), 0);
    assert_eq!(metrics.last_minute(ScannerMetricScanCycle).n, 0);
    assert_eq!(metrics.life_time_operations(), HashMap::from([("ReadMetadata".to_string(), 7), ("ScanCycle".to_string(), 1)]));

    let delete = lifecycle::DELETE_ACTION;
    metrics.actions[delete.0 as usize].store(4, SeqCst);
    metrics.time_ilm(lifecycle::NONE_ACTION)(3);
    metrics.time_ilm(lifecycle::ACTION_COUNT)(3);
    assert_eq!(metrics.lifetime_actions(delete), 4);
    assert_eq!(metrics.lifetime_actions(lifecycle::NONE_ACTION), 0);
    assert_eq!(metrics.lifetime_actions(lifecycle::ACTION_COUNT), 0);
    assert_eq!(metrics.last_minute_actions(lifecycle::ACTION_COUNT).n, 0);
    assert_eq!(metrics.last_minute_actions(lifecycle::NONE_ACTION).n, 0);
    assert_eq!(metrics.life_time_lifecycle_actions(), HashMap::from([("DeleteAction".to_string(), 4)]));

    let duration = Duration::from_millis(5);
    let started = UNIX_EPOCH + Duration::from_secs(1000);
    let trace = crate::scanner_trace(ScannerMetricReadMetadata, started, duration, "bucket/object", HashMap::from([("phase".into(), "read".into())]));
    assert_eq!(ScannerMetricReadMetadata.to_string(), "ReadMetadata");
    assert_eq!(trace.trace_type, s3lite_admin_types::TRACE_SCANNER);
    assert_eq!(trace.func_name, "scanner.ReadMetadata");
    assert_eq!(trace.time, s3lite_time::Timestamp::from(started));
    assert_eq!(trace.duration, duration);
    assert_eq!(trace.path, "bucket/object");
    assert_eq!(trace.custom["phase"], "read");
}

#[test]
fn netperf_preserves_the_first_sample_through_later_disconnects() {
    use crate::NetPerfRX;
    use s3lite_time::Timestamp;
    use std::sync::atomic::Ordering::SeqCst;

    let rx = NetPerfRX::default();
    rx.rx.store(4096, SeqCst);
    rx.rx_sample.store(2048, SeqCst);
    rx.active_connections.store(2, SeqCst);
    *rx.last_to_connect.lock() = Timestamp::from_secs_nanos(100, 250_000_000);
    *rx.first_to_disconnect.lock() = Timestamp::from_secs_nanos(102, 750_000_000);
    rx.disconnect();
    assert_eq!(rx.active_connections(), 1);
    assert_eq!(rx.sample(), (2048.0, chrono::Duration::milliseconds(2500)));
    assert_eq!(rx.rx.load(SeqCst), 4096);

    rx.reset();
    assert_eq!(rx.active_connections(), 1);
    assert_eq!(rx.rx.load(SeqCst), 0);
    assert_eq!(rx.sample(), (0.0, chrono::Duration::zero()));
    assert_eq!(*rx.last_to_connect.lock(), Timestamp::default());
    assert_eq!(*rx.first_to_disconnect.lock(), Timestamp::default());
}

#[tokio::test]
async fn bootstrap_replay_skips_empty_messages_and_respects_a_canceled_reader() {
    use crate::{BOOTSTRAP_TRACE_LIMIT, BootstrapTracer};
    use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::pubsub;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let bounded = BootstrapTracer::default();
    for _ in 0..BOOTSTRAP_TRACE_LIMIT {
        bounded.record(TraceInfo::default());
    }
    bounded.record(TraceInfo { message: "last admitted".into(), ..Default::default() });
    bounded.record(TraceInfo { message: "overflow".into(), ..Default::default() });
    let stored = bounded.events();
    assert_eq!(stored.len(), BOOTSTRAP_TRACE_LIMIT + 1);
    assert_eq!(stored.last().unwrap().message, "last admitted");

    let tracer = BootstrapTracer::default();
    let event = TraceInfo {
        trace_type: TRACE_BOOTSTRAP,
        message: "configuration ready".into(),
        ..Default::default()
    };
    tracer.record(TraceInfo { message: String::new(), ..event.clone() });
    tracer.record(event.clone());
    let trace = pubsub::new(1);
    let (sender, mut receiver) = mpsc::channel(2);
    let subscriber = CancellationToken::new();
    trace.subscribe(TRACE_BOOTSTRAP, sender, subscriber.clone(), None).unwrap();
    let canceled = Ctx::background();
    canceled.cancel();
    tracer.publish(&canceled, &trace);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    tracer.publish(&Ctx::background(), &trace);
    assert_eq!(receiver.try_recv().unwrap(), event);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    subscriber.cancel();
    assert!(receiver.recv().await.is_none());
}

#[test]
fn incomplete_expiry_counts_keep_the_configured_reason_set() {
    use crate::{ILM_INCOMPLETE_ERROR, ILM_INCOMPLETE_LOCKED, new_ilm_incomplete_stats};

    let stats = new_ilm_incomplete_stats(&[ILM_INCOMPLETE_LOCKED, ILM_INCOMPLETE_ERROR]);
    let before = stats.snapshot();
    stats.add(ILM_INCOMPLETE_LOCKED);
    stats.add(ILM_INCOMPLETE_LOCKED);
    stats.add("arbitrary-label");
    assert_eq!(before[ILM_INCOMPLETE_LOCKED], 0);
    assert_eq!(
        stats.snapshot(),
        HashMap::from([(ILM_INCOMPLETE_LOCKED.to_string(), 2), (ILM_INCOMPLETE_ERROR.to_string(), 0)])
    );
}

#[test]
fn sample_families_keep_names_labels_help_and_sample_kind() {
    use crate::SampleFamily;
    use s3lite_promkit::Kind;

    let requests =
        SampleFamily::new("s3lite", "s3", "requests_total", "Completed S3 requests").labelled(&["api", "bucket"]);
    let counter = requests.counter(9.0, &["GetObject", "photos"]);
    assert_eq!(
        (counter.name.as_str(), counter.help.as_str()),
        ("s3lite_s3_requests_total", "Completed S3 requests")
    );
    assert_eq!((counter.kind, counter.value), (Kind::Counter, 9.0));
    assert_eq!(
        counter.labels,
        [
            ("api".to_owned(), "GetObject".to_owned()),
            ("bucket".to_owned(), "photos".to_owned())
        ]
    );

    let inflight = SampleFamily::new("s3lite", "", "inflight", "Current S3 requests");
    let gauge = inflight.gauge(2.0, &[]);
    assert_eq!(
        (gauge.name.as_str(), gauge.kind, gauge.value),
        ("s3lite_inflight", Kind::Gauge, 2.0)
    );
    assert!(gauge.labels.is_empty());
}

#[test]
fn request_latency_histogram_preserves_cumulative_buckets_and_label_scope() {
    use crate::{MetricDescription, get_histogram_metrics, ttfb_histogram};
    use s3lite_promkit::Collector;

    let hist = ttfb_histogram("Time until the first byte", &["api", "bucket"]);
    let operation = hist.with_label_values(&["GetObject", "Photos"]);
    operation.observe(0.075);
    operation.observe(12.0);
    let family = hist.collect();
    assert_eq!(family.len(), 1);
    assert_eq!(family[0].name(), "s3_ttfb_seconds");
    assert_eq!(family[0].help(), "Time until the first byte");

    let description = MetricDescription {
        name: "ttfb".into(),
        ..Default::default()
    };
    let metrics = get_histogram_metrics(&hist, description, true, true);
    let counts = metrics
        .iter()
        .map(|metric| (metric.variable_labels["le"].as_str(), metric.value))
        .collect::<Vec<_>>();
    assert_eq!(
        counts,
        [
            ("0.050", 0.0),
            ("0.100", 1.0),
            ("0.250", 1.0),
            ("0.500", 1.0),
            ("1.000", 1.0),
            ("2.500", 1.0),
            ("5.000", 1.0),
            ("10.000", 1.0),
            ("+Inf", 2.0),
        ]
    );
    assert!(metrics.iter().all(|metric| {
        metric.description.name == "ttfb"
            && metric.variable_labels["api"] == "getobject"
            && metric.variable_labels["bucket"] == "Photos"
    }));
}

#[test]
fn limited_histograms_keep_nonbucket_samples_and_the_first_buckets_by_name() {
    use crate::{MetricDescription, V2_METRICS_MAX_BUCKETS, get_histogram_metrics};
    use s3lite_promkit::{HistogramOpts, HistogramVec};

    let hist = HistogramVec::new(
        HistogramOpts::new("latency", "Latency").buckets(vec![1.0]),
        &["api", "bucket"],
    )
    .unwrap();
    hist.with_label_values(&["ListBuckets", ""]).observe(0.5);
    for index in (0..=V2_METRICS_MAX_BUCKETS).rev() {
        let bucket = format!("bucket-{index:03}");
        hist.with_label_values(&["GetObject", &bucket]).observe(0.75);
    }

    let description = MetricDescription::default();
    let limited = get_histogram_metrics(&hist, description.clone(), false, true);
    assert_eq!(limited.len(), (V2_METRICS_MAX_BUCKETS + 1) * 2);
    assert_eq!(limited[0].variable_labels["api"], "ListBuckets");
    assert_eq!(limited[0].variable_labels["bucket"], "");
    assert_eq!(limited[2].variable_labels["bucket"], "bucket-000");
    let first_excluded = format!("bucket-{V2_METRICS_MAX_BUCKETS:03}");
    assert!(
        !limited
            .iter()
            .any(|metric| metric.variable_labels["bucket"] == first_excluded)
    );

    let unlimited = get_histogram_metrics(&hist, description, false, false);
    let restored = unlimited
        .iter()
        .filter(|metric| metric.variable_labels["bucket"] == first_excluded)
        .collect::<Vec<_>>();
    assert_eq!(restored.len(), 2);
    assert!(
        restored
            .iter()
            .all(|metric| metric.variable_labels["api"] == "GetObject" && metric.value == 1.0)
    );
}

#[tokio::test]
async fn tier_metrics_report_per_tier_counts_and_histogram_observations() {
    use crate::TierMetrics;
    use std::time::Duration;

    let histogram = s3lite_promkit::HistogramVec::new(
        s3lite_promkit::HistogramOpts::new("tier_latency", "Tier latency").buckets(vec![1.0, 2.0]),
        &["tier"],
    )
    .unwrap();
    let metrics = TierMetrics { rw_mutex: Default::default(), requests_count: Default::default(), histogram };
    metrics.observe("COLD", Duration::from_millis(500));
    metrics.observe("WARM", Duration::from_secs(3));
    metrics.log_success("COLD");
    metrics.log_failure("WARM");
    let report = metrics.report().await;
    let cold = report
        .iter()
        .find(|metric| {
            metric.description.name == crate::TIER_REQUESTS_SUCCESS && metric.variable_labels["tier"] == "COLD"
        })
        .unwrap();
    let warm = report
        .iter()
        .find(|metric| {
            metric.description.name == crate::TIER_REQUESTS_FAILURE && metric.variable_labels["tier"] == "WARM"
        })
        .unwrap();
    let positive_infinity = report
        .iter()
        .filter(|metric| {
            metric.description.name == crate::TTLB_DISTRIBUTION && metric.variable_labels["le"] == "+Inf"
        })
        .count();
    assert_eq!((cold.value, warm.value, positive_infinity), (1.0, 1.0, 2));
}

#[test]
fn v2_samples_preserve_descriptions_and_clone_their_label_and_histogram_maps() {
    use crate::{COUNTER_METRIC, MetricDescription, MetricV2};

    let description = MetricDescription::new(
        "s3lite_node".into(),
        "requests".into(),
        "retries".into(),
        "Retries per operation",
        COUNTER_METRIC,
    );
    assert_eq!(description.namespace, "s3lite_node");
    assert_eq!(description.subsystem, "requests");
    assert_eq!(description.name, "retries");
    assert_eq!(description.help, "Retries per operation");
    let scalar = MetricV2::of(description.clone(), 12.5).labelled([("operation", "GET".into())]);
    assert_eq!(scalar.description, description);
    assert_eq!(scalar.value, 12.5);
    assert!(scalar.histogram.is_empty());
    assert_eq!(scalar.variable_labels["operation"], "GET");

    let mut histogram = MetricV2::histogram(description, "le", HashMap::from([("0.1".into(), 3), ("1".into(), 7)]))
        .labelled([("operation", "PUT".into()), ("bucket", "photos".into())]);
    histogram.static_labels.insert("cluster".into(), "local".into());
    histogram.value = 7.0;

    let mut snapshot = histogram.clone_();
    assert_eq!(snapshot.description, histogram.description);
    assert_eq!(snapshot.value, histogram.value);
    assert_eq!(snapshot.histogram_bucket_label, "le");
    assert_eq!(snapshot.static_labels, histogram.static_labels);
    assert_eq!(snapshot.variable_labels, histogram.variable_labels);
    assert_eq!(snapshot.histogram, histogram.histogram);

    snapshot.description.help.clear();
    snapshot.histogram_bucket_label.clear();
    snapshot.static_labels.clear();
    snapshot.variable_labels.remove("bucket");
    snapshot.histogram.insert("1".into(), 9);
    assert_eq!(histogram.description.help, "Retries per operation");
    assert_eq!(histogram.histogram_bucket_label, "le");
    assert_eq!(histogram.static_labels["cluster"], "local");
    assert_eq!(histogram.variable_labels["bucket"], "photos");
    assert_eq!(histogram.histogram["1"], 7);
}

#[test]
fn registering_a_v2_reader_is_lazy_and_replaces_the_old_cache() {
    use crate::{MetricsDependencies, MetricsGroupOpts, MetricsGroupV2};
    use std::sync::Arc;
    use std::time::Duration;

    struct Dependencies;
    impl MetricsDependencies for Dependencies {
        fn dependencies_are_up(&self, _: &MetricsGroupOpts) -> bool {
            panic!("registration must not check process dependencies");
        }
    }

    static DEPS: Dependencies = Dependencies;
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(5),
        ..Default::default()
    };
    group.register_read(&DEPS, |_| async { panic!("registration must not read samples") });
    let first = group.metrics_cache.clone().unwrap();
    group.register_read(&DEPS, |_| async { panic!("replacement must not read samples") });

    assert!(!Arc::ptr_eq(&first, group.metrics_cache.as_ref().unwrap()));
    assert_eq!(group.cache_interval, Duration::from_secs(5));
}

#[test]
fn counters_keep_their_sample_kind_and_omit_nonpositive_observations() {
    use crate::{MetricDescriptor, MetricType};

    let name = "requests";
    let descriptor = MetricDescriptor {
        name: name.into(),
        type_: MetricType::Counter,
        help: "Successful requests".to_string(),
        variable_labels: vec!["method".to_string()],
        ..Default::default()
    };
    let mut values = new_metric_values(HashMap::from([(name.into(), descriptor)]));
    values.set(name, 3.0, &["method", "GET"]);
    values.set(name, 0.0, &["method", "HEAD"]);
    values.set(name, -1.0, &["method", "PUT"]);
    let samples = values.to_prom_metrics("s3lite_http", &HashMap::from([("cluster".into(), "edge".into())]));

    assert_eq!(samples.len(), 1);
    let sample = &samples[0];
    assert_eq!(sample.name, "s3lite_http_requests");
    assert_eq!(sample.kind, s3lite_promkit::Kind::Counter);
    assert_eq!(sample.value, 3.0);
    assert_eq!(
        sample.labels,
        [
            ("method".to_string(), "GET".to_string()),
            ("cluster".to_string(), "edge".to_string())
        ]
    );
}
