use super::*;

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
