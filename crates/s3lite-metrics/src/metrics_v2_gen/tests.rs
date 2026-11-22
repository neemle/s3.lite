//! The wire form of the v2 metrics that the nodes hand each other: every type survives the trip, a cut message is refused
//! and a field of a newer writer is skipped.
use s3lite_service_core::cmd::CLUSTER_METRIC_NAMESPACE;
use s3lite_service_core::cmd::COUNTER_METRIC;
use s3lite_service_core::cmd::DRIVE_SUBSYSTEM;
use std::time::Duration;
use s3lite_service_core::cmd::GAUGE_METRIC;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricDescription;
use s3lite_service_core::cmd::MetricName;
use s3lite_service_core::cmd::MetricNamespace;
use s3lite_service_core::cmd::MetricSubsystem;
use s3lite_service_core::cmd::MetricTypeV2;
use s3lite_service_core::cmd::MetricV2;
use s3lite_service_core::cmd::MetricsGroupOpts;
use s3lite_service_core::cmd::MetricsGroupV2;
use crate::metric_name_marshal_msg;
use crate::metric_name_unmarshal_msg;
use crate::metric_namespace_marshal_msg;
use crate::metric_namespace_unmarshal_msg;
use crate::metric_subsystem_marshal_msg;
use crate::metric_subsystem_unmarshal_msg;
use crate::metric_type_v2_marshal_msg;
use crate::metric_type_v2_unmarshal_msg;
use std::borrow::Cow;

fn description() -> MetricDescription {
    MetricDescription::new(CLUSTER_METRIC_NAMESPACE, DRIVE_SUBSYSTEM, Cow::Borrowed("errors_total"), "Total drive errors", COUNTER_METRIC)
}

fn metric() -> MetricV2 {
    MetricV2 {
        description: description(),
        static_labels: HashMap::from([("tier".to_string(), "hot".to_string())]),
        value: 12.5,
        variable_labels: HashMap::from([("drive".to_string(), "/mnt/d1".to_string()), ("server".to_string(), "node-1".to_string())]),
        histogram_bucket_label: "le".to_string(),
        histogram: HashMap::from([("0.5".to_string(), 3), ("+Inf".to_string(), 9)]),
    }
}

fn all_options() -> MetricsGroupOpts {
    MetricsGroupOpts {
        depend_global_object_api: true,
        depend_global_auth_n_plugin: false,
        depend_global_site_replication_sys: true,
        depend_global_notification_sys: false,
        depend_global_kms: true,
        bucket_only: false,
        depend_global_lambda_target_list: true,
        depend_global_iam_sys: false,
        depend_global_lock_server: true,
        depend_global_is_dist_erasure: false,
        depend_global_background_heal_state: true,
        depend_bucket_target_sys: false,
    }
}

#[test]
fn a_description_survives_the_trip() {
    let bytes = description().marshal_msg(Vec::new()).unwrap();
    let mut back = MetricDescription::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back, description());
}

#[test]
fn a_metric_survives_the_trip() {
    let bytes = metric().marshal_msg(Vec::new()).unwrap();
    let mut back = MetricV2::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back.description, description());
    assert_eq!((back.value, back.histogram_bucket_label.as_str()), (12.5, "le"));
    assert_eq!(back.static_labels, metric().static_labels);
    assert_eq!(back.variable_labels, metric().variable_labels);
    assert_eq!(back.histogram, metric().histogram);
}

#[test]
fn a_metric_that_is_cut_short_is_refused() {
    let bytes = metric().marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(MetricV2::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
}

#[test]
fn a_description_that_is_cut_short_is_refused() {
    let bytes = description().marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        assert!(MetricDescription::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
}

#[test]
fn a_field_of_a_newer_writer_is_skipped() {
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "FromTheFuture");
    bytes = msgp::append_int64(bytes, 1);
    bytes = msgp::append_string(bytes, "Value");
    bytes = msgp::append_float64(bytes, 4.0);
    let mut back = MetricV2::default();
    back.unmarshal_msg(&bytes).unwrap();
    assert_eq!(back.value, 4.0);

    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "FromTheFuture");
    bytes = msgp::append_bool(bytes, true);
    bytes = msgp::append_string(bytes, "Help");
    bytes = msgp::append_string(bytes, "Some help");
    let mut back = MetricDescription::default();
    back.unmarshal_msg(&bytes).unwrap();
    assert_eq!(back.help, "Some help");
}

#[test]
fn the_collector_options_survive_the_trip() {
    let bytes = all_options().marshal_msg(Vec::new()).unwrap();
    let mut back = MetricsGroupOpts::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(format!("{back:?}"), format!("{:?}", all_options()));
}

#[test]
fn collector_options_that_are_cut_short_are_refused_and_a_newer_field_is_skipped() {
    let bytes = all_options().marshal_msg(Vec::new()).unwrap();
    for length in [0, 1, 5, bytes.len() / 2, bytes.len() - 1] {
        assert!(MetricsGroupOpts::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
    let mut skipped = msgp::append_map_header(Vec::new(), 2);
    skipped = msgp::append_string(skipped, "FromTheFuture");
    skipped = msgp::append_int64(skipped, 3);
    skipped = msgp::append_string(skipped, "bucketOnly");
    skipped = msgp::append_bool(skipped, true);
    let mut back = MetricsGroupOpts::default();
    back.unmarshal_msg(&skipped).unwrap();
    assert!(back.bucket_only);
}

#[test]
fn a_group_carries_its_interval_and_options_and_not_its_cache() {
    let group = MetricsGroupV2 { cache_interval: Duration::from_secs(10), metrics_group_opts: all_options(), ..Default::default() };
    let bytes = group.marshal_msg(Vec::new()).unwrap();
    let mut back = MetricsGroupV2::default();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back.cache_interval, Duration::from_secs(10));
    assert_eq!(format!("{:?}", back.metrics_group_opts), format!("{:?}", all_options()));
    assert!(back.metrics_cache.is_none());
}

#[test]
fn a_group_that_is_cut_short_is_refused_and_a_newer_field_is_skipped() {
    let bytes = MetricsGroupV2::default().marshal_msg(Vec::new()).unwrap();
    for length in [0, 1, 8, bytes.len() - 1] {
        assert!(MetricsGroupV2::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
    }
    let mut skipped = msgp::append_map_header(Vec::new(), 2);
    skipped = msgp::append_string(skipped, "FromTheFuture");
    skipped = msgp::append_bool(skipped, false);
    skipped = msgp::append_string(skipped, "cacheInterval");
    skipped = msgp::append_duration(skipped, 5_000_000_000);
    let mut back = MetricsGroupV2::default();
    back.unmarshal_msg(&skipped).unwrap();
    assert_eq!(back.cache_interval, Duration::from_secs(5));
}

#[test]
fn the_label_strings_have_a_codec_of_their_own() {
    let name: MetricName = Cow::Borrowed("errors_total");
    let bytes = metric_name_marshal_msg(&name, Vec::new()).unwrap();
    let mut back: MetricName = Cow::Borrowed("");
    assert!(metric_name_unmarshal_msg(&mut back, &bytes).unwrap().is_empty());
    assert_eq!(back, "errors_total");
    assert!(metric_name_unmarshal_msg(&mut back, &bytes[..bytes.len() - 1]).is_err());
    let namespace: MetricNamespace = Cow::Borrowed("minio_cluster");
    let mut namespace_back: MetricNamespace = Cow::Borrowed("");
    metric_namespace_unmarshal_msg(&mut namespace_back, &metric_namespace_marshal_msg(&namespace, Vec::new()).unwrap()).unwrap();
    assert_eq!(namespace_back, namespace);
    let subsystem: MetricSubsystem = Cow::Borrowed("drive");
    let mut subsystem_back: MetricSubsystem = Cow::Borrowed("");
    metric_subsystem_unmarshal_msg(&mut subsystem_back, &metric_subsystem_marshal_msg(&subsystem, Vec::new()).unwrap()).unwrap();
    assert_eq!(subsystem_back, subsystem);
    let kind: MetricTypeV2 = GAUGE_METRIC;
    let mut kind_back: MetricTypeV2 = Cow::Borrowed("");
    metric_type_v2_unmarshal_msg(&mut kind_back, &metric_type_v2_marshal_msg(&kind, Vec::new()).unwrap()).unwrap();
    assert_eq!(kind_back, GAUGE_METRIC);
}
