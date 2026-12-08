use crate::cmd::TeleState;
use crate::cmd::{
    AUDIT_SUBSYSTEM, AppState, BackgroundHealView, COUNTER_METRIC, GAUGE_METRIC, MetricDescription, MetricTypeV2, MetricV2, MetricsGroupOpts, MetricsGroupV2, NOTIFY_SUBSYSTEM, NotifyState, SRV_NAMESPACE, ServerHTTPStats, V2_METRICS_MAX_BUCKETS, get_bucket_s3_requests4xx_errors_md,
    get_bucket_s3_requests5xx_errors_md, get_bucket_s3_requests_canceled_md,
    get_bucket_s3_requests_in_flight_md, get_bucket_s3_requests_total_md,
    get_bucket_traffic_received_bytes, get_bucket_traffic_sent_bytes, get_heal_last_activity_time_md,
    get_heal_objects_fail_total_md, get_heal_objects_heal_total_md, get_heal_objects_total_md,
    get_incoming_s3_requests_md, get_inter_node_received_bytes_md, get_inter_node_sent_bytes_md,
    get_internode_failed_requests, get_internode_tcp_avg_duration, get_internode_tcp_dial_timeout, get_node_offline_total_md,
    get_node_online_total_md,
    get_s3_received_bytes_md, get_s3_rejected_auth_requests_total_md,
    get_s3_rejected_header_requests_total_md, get_s3_rejected_invalid_requests_total_md,
    get_s3_rejected_timestamp_requests_total_md, get_s3_requests4xx_errors_md,
    get_s3_requests5xx_errors_md, get_s3_requests_canceled_md, get_s3_requests_errors_md,
    get_s3_requests_in_flight_md, get_s3_requests_in_queue_md, get_s3_requests_total_md,
    get_s3_sent_bytes_md, map_keys_sorted, time_since_nanos,
};
use std::sync::Arc;
use std::time::Duration;
use std::borrow::Cow;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use s3lite_http::internal::rest;

pub fn get_node_health_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(60),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::with_capacity(16);
        let (nodes_up, nodes_down) = app.notify.notification_sys.read().clone().unwrap().get_peer_online_count();
        metrics.push(MetricV2::of(get_node_online_total_md(), nodes_up as f64));
        metrics.push(MetricV2::of(get_node_offline_total_md(), nodes_down as f64));
        metrics
    });
    Arc::new(mg)
}

pub fn get_srv_healing_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::new();
        let Some(bg_seq) = app.heal.background_view.as_ref() else { return metrics };
        if !bg_seq.is_running() {
            return metrics;
        }

        let Some(last_heal_activity) = bg_seq.last_heal_activity() else { return metrics };

        metrics = Vec::with_capacity(5);
        metrics.push(MetricV2::of(get_heal_last_activity_time_md(), time_since_nanos(last_heal_activity)));
        metrics.extend(get_objects_scanned(&*bg_seq));
        metrics.extend(get_healed_items(&*bg_seq));
        metrics.extend(get_failed_items(&*bg_seq));
        metrics
    });
    Arc::new(mg)
}

pub fn get_failed_items(seq: &dyn BackgroundHealView) -> Vec<MetricV2> {
    let items = seq.failed_items();
    let mut metrics: Vec<MetricV2> = Vec::with_capacity(items.len());
    for (k, count) in items.iter() {
        metrics.push(MetricV2::of(get_heal_objects_fail_total_md(), *count as f64).labelled([("type", k.to_string())]));
    }
    metrics
}

pub fn get_healed_items(seq: &dyn BackgroundHealView) -> Vec<MetricV2> {
    let items = seq.healed_items();
    let mut metrics: Vec<MetricV2> = Vec::with_capacity(items.len());
    for (k, count) in items.iter() {
        metrics.push(MetricV2::of(get_heal_objects_heal_total_md(), *count as f64).labelled([("type", k.to_string())]));
    }
    metrics
}

pub fn get_objects_scanned(seq: &dyn BackgroundHealView) -> Vec<MetricV2> {
    let items = seq.scanned_items();
    let mut metrics: Vec<MetricV2> = Vec::with_capacity(items.len());
    for (k, count) in items.iter() {
        metrics.push(MetricV2::of(get_heal_objects_total_md(), *count as f64).labelled([("type", k.to_string())]));
    }
    metrics
}

pub fn get_dist_lock_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(1),
        metrics_group_opts: options,
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let state = app.infra.lock_server.read().clone().unwrap().stats();

        let mut metrics: Vec<MetricV2> = Vec::with_capacity(3);
        metrics.push(MetricV2::of(MetricDescription::new(SRV_NAMESPACE.get().into(), "locks".into(), "total".into(), "Number of current locks on this peer".to_string(), GAUGE_METRIC), state.total as f64));
        metrics.push(MetricV2::of(MetricDescription::new(SRV_NAMESPACE.get().into(), "locks".into(), "write_total".into(), "Number of current WRITE locks on this peer".to_string(), GAUGE_METRIC), state.writes as f64));
        metrics.push(MetricV2::of(MetricDescription::new(SRV_NAMESPACE.get().into(), "locks".into(), "read_total".into(), "Number of current READ locks on this peer".to_string(), GAUGE_METRIC), state.reads as f64));
        metrics
    });
    Arc::new(mg)
}

/// The metrics of the event notification targets.
pub(super) fn notify_target_metrics(notify: &NotifyState) -> Vec<MetricV2> {
    let Some(event_notifier) = notify.event_notifier.read().clone() else {
        return Vec::new();
    };
    let stats = event_notifier.target_list().stats();
    let notify = |name: &str, help: &str, type_: MetricTypeV2| MetricDescription::new(SRV_NAMESPACE.get().into(), NOTIFY_SUBSYSTEM, Cow::Owned(name.to_string()), help, type_);
    let mut metrics = vec![
        MetricV2::of(notify("current_send_in_progress", &format!("Number of concurrent async Send calls active to all targets (deprecated, please use '{SRV_NAMESPACE}_notify_target_current_send_in_progress' instead)"), GAUGE_METRIC), stats.current_send_calls as f64),
        MetricV2::of(notify("events_skipped_total", "Events that were skipped to be sent to the targets due to the in-memory queue being full", COUNTER_METRIC), stats.events_skipped as f64),
        MetricV2::of(notify("events_errors_total", &format!("Events that were failed to be sent to the targets (deprecated, please use '{SRV_NAMESPACE}_notify_target_failed_events' instead)"), COUNTER_METRIC), stats.events_errors_total as f64),
        MetricV2::of(notify("events_sent_total", &format!("Total number of events sent to the targets (deprecated, please use '{SRV_NAMESPACE}_notify_target_total_events' instead)"), COUNTER_METRIC), stats.total_events as f64),
    ];
    for (id, state) in stats.target_stats.iter() {
        let samples = [
            (notify("target_total_events", "Total number of events sent (or) queued to the target", COUNTER_METRIC), state.total_events as f64),
            (notify("target_failed_events", "Number of events failed to be sent (or) queued to the target", COUNTER_METRIC), state.failed_events as f64),
            (notify("target_current_send_in_progress", "Number of concurrent async Send calls active to the target", GAUGE_METRIC), state.current_send_calls as f64),
            (notify("target_queue_length", "Number of events currently staged in the queue_dir configured for the target", GAUGE_METRIC), state.current_queue as f64),
        ];
        metrics.extend(samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("target_id", id.id.clone()), ("target_name", id.name.clone())])));
    }
    metrics
}

/// The metrics of the audit and system log targets.
pub(super) fn audit_target_metrics() -> Vec<MetricV2> {
    let audit = |name: &str, help: &str, type_: MetricTypeV2| MetricDescription::new(SRV_NAMESPACE.get().into(), AUDIT_SUBSYSTEM, Cow::Owned(name.to_string()), help, type_);
    let mut metrics = Vec::new();
    for (id, state) in logger::current_stats().iter() {
        let samples = [
            (audit("target_queue_length", "Number of unsent messages in queue for target", GAUGE_METRIC), state.queue_length as f64),
            (audit("total_messages", "Total number of messages sent since start", COUNTER_METRIC), state.total_messages as f64),
            (audit("failed_messages", "Total number of messages that failed to send since start", COUNTER_METRIC), state.failed_messages as f64),
        ];
        metrics.extend(samples.into_iter().map(|(description, value)| MetricV2::of(description, value).labelled([("target_id", id.clone())])));
    }
    metrics
}

pub fn get_notification_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };
    group.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics = notify_target_metrics(&app.notify);
        // Audit and system:
        metrics.extend(audit_target_metrics());
        metrics
    });
    Arc::new(group)
}

/// The per-API request counters of the whole server (`stats` maps an API to its count).
fn server_api_metrics(http_stats: &ServerHTTPStats) -> Vec<MetricV2> {
    let per_api = [
        (get_s3_requests_in_flight_md(), &http_stats.current_s3_requests),
        (get_s3_requests_total_md(), &http_stats.total_s3_requests),
        (get_s3_requests_errors_md(), &http_stats.total_s3_errors),
        (get_s3_requests5xx_errors_md(), &http_stats.total_s35xx_errors),
        (get_s3_requests4xx_errors_md(), &http_stats.total_s34xx_errors),
        (get_s3_requests_canceled_md(), &http_stats.total_s3_canceled),
    ];
    per_api
        .into_iter()
        .flat_map(|(description, stats)| stats.api_stats.iter().map(move |(api, value)| MetricV2::of(description.clone(), *value as f64).labelled([("api", api.clone())])).collect::<Vec<_>>())
        .collect()
}

/// The HTTP metrics of the server: the rejected and queued requests, then the per-API counters.
pub(super) fn server_http_metrics(tele: &TeleState) -> Vec<MetricV2> {
    let http_stats = tele.http_stats.to_server_http_stats(true);
    let mut metrics = vec![
        MetricV2::of(get_s3_rejected_auth_requests_total_md(), http_stats.total_s3_rejected_auth as f64),
        MetricV2::of(get_s3_rejected_timestamp_requests_total_md(), http_stats.total_s3_rejected_time as f64),
        MetricV2::of(get_s3_rejected_header_requests_total_md(), http_stats.total_s3_rejected_header as f64),
        MetricV2::of(get_s3_rejected_invalid_requests_total_md(), http_stats.total_s3_rejected_invalid as f64),
        MetricV2::of(get_s3_requests_in_queue_md(), http_stats.s3_requests_in_queue as f64),
        MetricV2::of(get_incoming_s3_requests_md(), http_stats.s3_requests_incoming as f64),
    ];
    metrics.extend(server_api_metrics(&http_stats));
    metrics
}

/// The traffic and the per-API request counters of the buckets with the most traffic.
pub(super) fn bucket_http_metrics(tele: &TeleState) -> Vec<MetricV2> {
    let mut metrics: Vec<MetricV2> = Vec::new();
    // If we have too many, limit them
    let connection_stats = tele.bucket_conn_stats.get_s3_in_out_bytes().unwrap_or_default();
    let mut buckets = map_keys_sorted(&connection_stats);
    buckets.truncate(std::cmp::min(V2_METRICS_MAX_BUCKETS, buckets.len()));

    for bucket in buckets.iter() {
        let traffic = &connection_stats[bucket];
        if traffic.in_ > 0 {
            metrics.push(MetricV2::of(get_bucket_traffic_received_bytes(), traffic.in_ as f64).labelled([("bucket", bucket.clone())]));
        }
        if traffic.out > 0 {
            metrics.push(MetricV2::of(get_bucket_traffic_sent_bytes(), traffic.out as f64).labelled([("bucket", bucket.clone())]));
        }

        let http_stats = tele.bucket_http_stats.load(bucket);
        let per_api = [
            (get_bucket_s3_requests_in_flight_md(), http_stats.current_s3_requests.load(true)),
            (get_bucket_s3_requests_total_md(), http_stats.total_s3_requests.load(true)),
            (get_bucket_s3_requests_canceled_md(), http_stats.total_s3_canceled.load(true)),
            (get_bucket_s3_requests4xx_errors_md(), http_stats.total_s34xx_errors.load(true)),
            (get_bucket_s3_requests5xx_errors_md(), http_stats.total_s35xx_errors.load(true)),
        ];
        for (description, counts) in per_api.iter() {
            for (api, value) in counts.iter() {
                metrics.push(MetricV2::of(description.clone(), *value as f64).labelled([("bucket", bucket.clone()), ("api", api.clone())]));
            }
        }
    }
    metrics
}

pub fn get_http_metrics(app: &'static AppState, options: MetricsGroupOpts) -> Arc<MetricsGroupV2> {
    let tele: &'static TeleState = &app.tele;
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        metrics_group_opts: options,
        ..Default::default()
    };
    // The reference closure reads mg.metricsGroupOpts.bucketOnly
    let bucket_only = options.bucket_only;
    group.register_read(app, move |_ctx: Ctx| async move {
        if bucket_only { bucket_http_metrics(tele) } else { server_http_metrics(tele) }
    });
    Arc::new(group)
}

pub fn get_network_metrics(app: &'static AppState) -> Arc<MetricsGroupV2> {
    let host = app.host_ports();
    let tele: &'static TeleState = &app.tele;
    let mut mg = MetricsGroupV2 {
        cache_interval: Duration::from_secs(10),
        ..Default::default()
    };
    mg.register_read(app, move |_ctx: Ctx| async move {
        let mut metrics: Vec<MetricV2> = Vec::with_capacity(10);
        let conn_stats = tele.conn_stats.to_server_conn_stats();
        let rpc_stats = rest::get_rpc_stats();
        if host.node.is_dist_erasure() {
            metrics.push(MetricV2::of(get_internode_failed_requests(), rpc_stats.errs as f64));
            metrics.push(MetricV2::of(get_internode_tcp_dial_timeout(), rpc_stats.dial_errs as f64));
            metrics.push(MetricV2::of(get_internode_tcp_avg_duration(), rpc_stats.dial_avg_duration as f64));
            metrics.push(MetricV2::of(get_inter_node_sent_bytes_md(), conn_stats.internode_output_bytes as f64));
            metrics.push(MetricV2::of(get_inter_node_received_bytes_md(), conn_stats.internode_input_bytes as f64));
        }
        metrics.push(MetricV2::of(get_s3_sent_bytes_md(), conn_stats.s3_output_bytes as f64));
        metrics.push(MetricV2::of(get_s3_received_bytes_md(), conn_stats.s3_input_bytes as f64));
        metrics
    });
    Arc::new(mg)
}
