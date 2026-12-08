//! The v2 scrape pipeline without a node: the groups publish their metrics to a channel, the collectors turn them into
//! samples and a scrape source answers 503 until its collector exists.

use s3lite_ctx::Ctx;
use s3lite_promkit as prom;
use crate::metrics_v2::metrics_handler::publish_metric;
use tokio::sync::mpsc;
use crate::cmd::{
    AppState, DRIVE_SUBSYSTEM, GAUGE_METRIC, MetricDescription, MetricV2, MetricsGroupV2,
    NODE_METRIC_NAMESPACE, SERVER_NAME, get_ordered_label_value_arrays, metrics_bucket_handler,
    metrics_node_handler, metrics_resource_handler, metrics_server_handler,
    new_srv_bucket_collector, new_srv_cluster_collector, new_srv_collector_node,
    populate_and_publish, report_metrics, to_snake,
};
use std::sync::Arc;
use std::time::Duration;
use std::collections::HashMap;
use std::borrow::Cow;

fn app_named(name: &str) -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = name.to_string();
    app
}

fn gauge(name: &'static str, value: f64) -> MetricV2 {
    MetricV2::of(MetricDescription::new(NODE_METRIC_NAMESPACE.get().into(), DRIVE_SUBSYSTEM, Cow::Borrowed(name), "A test gauge", GAUGE_METRIC), value)
}

fn group_of(app: &'static AppState, metrics: Vec<MetricV2>) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 { cache_interval: Duration::from_secs(60), ..Default::default() };
    group.register_read(app, move |_ctx: Ctx| {
        let metrics = metrics.clone();
        async move { metrics }
    });
    Arc::new(group)
}

async fn received(mut receiver: mpsc::Receiver<MetricV2>) -> Vec<MetricV2> {
    let mut metrics = Vec::new();
    while let Some(metric) = receiver.recv().await {
        metrics.push(metric);
    }
    metrics
}

#[test]
fn a_camel_case_name_becomes_snake_case() {
    let cases = [
        ("BatchJob", "batch_job"),
        ("KeyRotate", "key_rotate"),
        ("replicate", "replicate"),
        ("HTTPServer", "http_server"),
        ("ID", "id"),
        ("A", "a"),
        ("", ""),
        ("Expire", "expire"),
    ];
    for (camel, snake) in cases {
        assert_eq!(to_snake(camel), snake, "{camel}");
    }
}

#[test]
fn labels_and_values_come_out_in_the_same_order() {
    let labels = HashMap::from([("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string()), ("c".to_string(), "3".to_string())]);
    let (names, values) = get_ordered_label_value_arrays(&labels);
    assert_eq!(names.len(), 3);
    for (name, value) in names.iter().zip(&values) {
        assert_eq!(&labels[name], value);
    }
    assert_eq!(get_ordered_label_value_arrays(&HashMap::new()), (Vec::new(), Vec::new()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_groups_publish_in_order_until_the_publisher_stops() {
    let app = app_named("node-1");
    let groups = vec![group_of(app, vec![gauge("one", 1.0), gauge("two", 2.0)]), group_of(app, vec![gauge("three", 3.0)])];
    let mut all = Vec::new();
    populate_and_publish(&groups, |metric| {
        all.push(metric.value);
        std::future::ready(true)
    })
    .await;
    assert_eq!(all, [1.0, 2.0, 3.0]);

    let mut first_only = Vec::new();
    populate_and_publish(&groups, |metric| {
        first_only.push(metric.value);
        std::future::ready(false)
    })
    .await;
    assert_eq!(first_only, [1.0], "a publisher that is done ends the report");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_labels_each_metric_with_the_server() {
    let app = app_named("node-7");
    let groups = vec![group_of(app, vec![gauge("one", 1.0), gauge("two", 2.0)])];
    let metrics = received(report_metrics(app.host_ports(), &Ctx::background(), groups)).await;
    assert_eq!(metrics.iter().map(|metric| metric.value).collect::<Vec<_>>(), [1.0, 2.0]);
    assert!(metrics.iter().all(|metric| metric.variable_labels[SERVER_NAME] == "node-7"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_ends_when_its_context_is_cancelled_while_nobody_reads() {
    let app = app_named("node-1");
    let groups = vec![group_of(app, vec![gauge("one", 1.0), gauge("two", 2.0), gauge("three", 3.0)])];
    let ctx = Ctx::background().child();
    let receiver = report_metrics(app.host_ports(), &ctx, groups);
    tokio::time::sleep(Duration::from_millis(300)).await;
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let metrics = received(receiver).await;
    assert_eq!(metrics.iter().map(|metric| metric.value).collect::<Vec<_>>(), [1.0], "the metric the channel held; the next one found nobody reading");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_stops_when_the_reader_is_gone() {
    let app = app_named("node-1");
    let (sender, receiver) = mpsc::channel(1);
    drop(receiver);
    let sent = publish_metric(app.host_ports(), sender, Ctx::background().to_token(), gauge("one", 1.0)).await;
    assert!(!sent, "the receiver of the channel was dropped");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_collector_adds_its_server_name_and_the_version_to_the_samples() {
    let app = app_named("node-3");
    let metric = gauge("used", 10.0).labelled([("drive", "/d1".to_string())]);
    let collector = new_srv_collector_node(app, vec![group_of(app, vec![metric])]);
    let samples = prom::SampleSource::samples(&*collector).await;
    assert_eq!(samples.len(), 1);
    let sample = &samples[0];
    assert_eq!((sample.name.as_str(), sample.value, sample.kind), ("s3lite_node_drive_used", 10.0, prom::Kind::Gauge));
    let labels: HashMap<&str, &str> = sample.labels.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    assert_eq!(labels, HashMap::from([("drive", "/d1"), ("server", "node-3")]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_and_bucket_collectors_answer_with_their_own_samples_while_the_notification_system_is_down() {
    let app = app_named("node-3");
    let groups = vec![group_of(app, vec![gauge("used", 10.0)])];
    let cluster = prom::SampleSource::samples(&*new_srv_cluster_collector(app, groups.clone())).await;
    let bucket = prom::SampleSource::samples(&*new_srv_bucket_collector(app, groups)).await;
    for samples in [cluster, bucket] {
        assert_eq!(samples.len(), 1);
        assert_eq!((samples[0].name.as_str(), samples[0].value), ("s3lite_node_drive_used", 10.0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scrape_before_the_collector_exists_is_answered_not_initialized() {
    let app = app_named("node-1");
    for source in [metrics_server_handler(&app.tele), metrics_bucket_handler(&app.tele), metrics_node_handler(&app.tele), metrics_resource_handler(&app.tele)] {
        let error = source.scrape().await.expect_err("no collector yet");
        assert_eq!(error.http_status_code, 503, "{}", source.func_name);
        assert_eq!(error.code, "XS3liteServerNotInitialized", "{}", source.func_name);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scrape_serves_the_samples_of_the_collector_that_exists_by_then() {
    let app = app_named("node-9");
    let source = metrics_node_handler(&app.tele);
    assert_eq!(source.func_name, "handler.MetricsNode");
    *app.tele.node_collector.write() = Some(new_srv_collector_node(app, vec![group_of(app, vec![gauge("used", 10.0)])]));
    let body = String::from_utf8(source.scrape().await.expect("served")).unwrap();
    assert!(body.contains("s3lite_node_drive_used{server=\"node-9\"} 10"), "{body}");
    assert!(body.contains("# TYPE s3lite_node_drive_used gauge"), "{body}");
}

#[tokio::test]
async fn cluster_and_bucket_scrapes_include_local_metrics_with_an_empty_peer_directory() {
    let app = app_named("node-5");
    app.notify.notification_sys.svc_set(Some(Arc::new(crate::NoPeers)));
    let groups = vec![group_of(app, vec![gauge("used", 10.0)])];
    *app.tele.cluster_collector.write() = Some(new_srv_cluster_collector(app, groups.clone()));
    *app.tele.bucket_collector.write() = Some(new_srv_bucket_collector(app, groups));
    for handler in [metrics_server_handler(&app.tele), metrics_bucket_handler(&app.tele)] {
        let body = String::from_utf8(handler.scrape().await.unwrap()).unwrap();
        assert!(body.contains("# TYPE s3lite_node_drive_used gauge"), "{body}");
        assert!(body.lines().any(|line| line.starts_with("s3lite_node_drive_used") && line.ends_with(" 10")), "{body}");
    }
}
