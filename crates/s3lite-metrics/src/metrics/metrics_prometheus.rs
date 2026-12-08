use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::cmd::{GLOBAL_CONTEXT, HealState, InfraState, NotifyState, ReplState, TeleState};
use s3lite_promkit as prom;
use crate::cmd::{
    AppState, AuthCtx, COMMIT_ID, DISK_NAMESPACE, HTTP_REQUESTS_DURATION, ReqHead, SRV_NAMESPACE,
    SampleFamily, VERSION, get_condition_values, get_local_server_property,
    get_online_offline_disks_stats, get_total_capacity, get_total_capacity_free,
    get_total_usable_capacity, get_total_usable_capacity_free, load_data_usage_from_backend,
    to_admin_api_err,
};
use std::time::Duration;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use s3lite_types::reloc::api_errors::APIError;
use s3lite_rpc_proto::cmd::AuthTokenError;
use anyhow::Result;
use s3lite_auth::auth;
use s3lite_policy::domain::policy;
use crate::metrics::constants::{BUCKET_NAMESPACE, HEAL_METRICS_NAMESPACE, INTER_NODE_NAMESPACE, S3_NAMESPACE, SRV_VERSION_INFO};

// Go `func init()` of metrics.go. TODO(port): must be called once at startup.
pub fn init_metrics(app: &'static AppState) {
    // The default registry is process-wide: a process that boots a server again (a test) registers once.
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        let reg = prom::prometheus::default_registry();
        reg.register(Box::new(HTTP_REQUESTS_DURATION.clone())).expect("register s3_ttfb_seconds");
        reg.register(Box::new(new_srv_collector(app))).expect("register the server collector");
        reg.register(Box::new(SRV_VERSION_INFO.clone())).expect("register version_info");
    });
}

/// The name the collector of the server statistics registers under: `{vendor}_stats`.
pub(crate) static SRV_COLLECTOR_NAME: Ident = Ident::name("_stats");

// newSrvCollector describes the collector: one placeholder descriptor, the samples are produced on every scrape.
pub fn new_srv_collector(app: &'static AppState) -> prom::Unchecked {
    prom::Unchecked::new(SRV_COLLECTOR_NAME.get(), "Statistics exposed by s3.lite server", move || srv_samples(app)).expect("the server collector descriptor")
}

// srvSamples is the Collect of the server collector.
pub fn srv_samples(app: &'static AppState) -> Vec<prom::Sample> {
    let tele = &app.tele;
    // Expose s3.lite's version information
    SRV_VERSION_INFO.with_label_values(&[VERSION, COMMIT_ID]).set(1.0);

    let mut out = Vec::new();
    storage_metrics_prometheus(app, &mut out);
    node_health_metrics_prometheus(&app.notify, &mut out);
    bucket_usage_metrics_prometheus(&app.infra, &app.repl, &mut out);
    network_metrics_prometheus(tele, &mut out);
    http_metrics_prometheus(tele, &mut out);
    healing_metrics_prometheus(&app.heal, &mut out);
    out
}

pub fn node_health_metrics_prometheus(notify: &NotifyState, out: &mut Vec<prom::Sample>) {
    let (nodes_up, nodes_down) = notify.notification_sys.get_peer_online_count();
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "nodes", "online", "Total number of s3.lite nodes online").gauge(nodes_up as f64, &[]));
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "nodes", "offline", "Total number of s3.lite nodes offline").gauge(nodes_down as f64, &[]));
}

// collects healing specific metrics for s3.lite instance in Prometheus specific format
// and sends to given channel
pub fn healing_metrics_prometheus(heal: &HealState, out: &mut Vec<prom::Sample>) {
    let Some(bg_seq) = heal.background_view.as_ref() else { return };
    if !bg_seq.is_running() {
        return;
    }

    let mut dur = Duration::ZERO;
    if let Some(last_heal_activity) = bg_seq.last_heal_activity() {
        dur = (Timestamp::now() - last_heal_activity).to_std().unwrap_or_default();
    }

    out.push(SampleFamily::new(HEAL_METRICS_NAMESPACE, "time", "since_last_activity", "Time elapsed (in nano seconds) since last self healing activity. This is set to -1 until initial self heal activity").gauge(dur.as_nanos() as f64, &[]));
    for (k, count) in bg_seq.scanned_items() {
        out.push(SampleFamily::new(HEAL_METRICS_NAMESPACE, "objects", "scanned", "Objects scanned since uptime").labelled(&["type"]).counter(count as f64, &[&k.to_string()]));
    }
    for (k, count) in bg_seq.healed_items() {
        out.push(SampleFamily::new(HEAL_METRICS_NAMESPACE, "objects", "healed", "Objects healed since uptime").labelled(&["type"]).counter(count as f64, &[&k.to_string()]));
    }
    for (k, count) in bg_seq.failed_items() {
        out.push(SampleFamily::new(HEAL_METRICS_NAMESPACE, "objects", "heal_failed", "Objects for which healing failed since uptime").labelled(&["type"]).counter(count as f64, &[&k.to_string()]));
    }
}

// collects http metrics for s3.lite server in Prometheus specific format
// and sends to given channel
pub fn http_metrics_prometheus(tele: &TeleState, out: &mut Vec<prom::Sample>) {
    let http_stats = tele.http_stats.to_server_http_stats(true);

    for (api, value) in &http_stats.current_s3_requests.api_stats {
        out.push(SampleFamily::new(S3_NAMESPACE, "requests", "current", "Total number of running s3 requests in current s3.lite server instance").labelled(&["api"]).counter(*value as f64, &[api]));
    }

    for (api, value) in &http_stats.total_s3_requests.api_stats {
        out.push(SampleFamily::new(S3_NAMESPACE, "requests", "total", "Total number of s3 requests in current s3.lite server instance").labelled(&["api"]).counter(*value as f64, &[api]));
    }

    for (api, value) in &http_stats.total_s3_errors.api_stats {
        out.push(SampleFamily::new(S3_NAMESPACE, "errors", "total", "Total number of s3 errors in current s3.lite server instance").labelled(&["api"]).counter(*value as f64, &[api]));
    }

    for (api, value) in &http_stats.total_s3_canceled.api_stats {
        out.push(SampleFamily::new(S3_NAMESPACE, "canceled", "total", "Total number of client canceled s3 request in current s3.lite server instance").labelled(&["api"]).counter(*value as f64, &[api]));
    }
}

// collects network metrics for s3.lite server in Prometheus specific format
// and sends to given channel
pub fn network_metrics_prometheus(tele: &TeleState, out: &mut Vec<prom::Sample>) {
    let conn_stats = tele.conn_stats.to_server_conn_stats();

    // Network Sent/Received Bytes (internode)
    out.push(SampleFamily::new(INTER_NODE_NAMESPACE, "tx", "bytes_total", "Total number of bytes sent to the other peer nodes by current s3.lite server instance").counter(conn_stats.internode_output_bytes as f64, &[]));

    out.push(SampleFamily::new(INTER_NODE_NAMESPACE, "rx", "bytes_total", "Total number of internode bytes received by current s3.lite server instance").counter(conn_stats.internode_input_bytes as f64, &[]));

    // Network Sent/Received Bytes (Outbound)
    out.push(SampleFamily::new(S3_NAMESPACE, "tx", "bytes_total", "Total number of s3 bytes sent by current s3.lite server instance").counter(conn_stats.s3_output_bytes as f64, &[]));

    out.push(SampleFamily::new(S3_NAMESPACE, "rx", "bytes_total", "Total number of s3 bytes received by current s3.lite server instance").counter(conn_stats.s3_input_bytes as f64, &[]));
}

// Populates prometheus with bucket usage metrics, this metrics
// is only enabled if scanner is enabled.
pub fn bucket_usage_metrics_prometheus(infra: &InfraState, repl: &ReplState, out: &mut Vec<prom::Sample>) {
    let obj_layer = infra.object_layer();
    // Service not initialized yet
    let Some(obj_layer) = obj_layer else { return };

    let data_usage_info = match s3lite_rt::block_on(load_data_usage_from_backend(&GLOBAL_CONTEXT.to_token(), obj_layer)) {
        Err(_err) => return,
        Ok(data_usage_info) => data_usage_info,
    };
    // data usage has not captured any data yet.
    if data_usage_info.last_update.is_zero() {
        return;
    }

    for (bucket, usage_info) in &data_usage_info.buckets_usage {
        let stat = s3lite_rt::block_on(repl.replication_stats.svc_arc().unwrap().get_latest_replication_stats(bucket));
        // Total space used by bucket
        out.push(SampleFamily::new(BUCKET_NAMESPACE, "usage", "size", "Total bucket size").labelled(&["bucket"]).gauge(usage_info.size as f64, &[bucket]));
        out.push(SampleFamily::new(BUCKET_NAMESPACE, "objects", "count", "Total number of objects in a bucket").labelled(&["bucket"]).gauge(usage_info.objects_count as f64, &[bucket]));
        out.push(SampleFamily::new("bucket", "replication", "successful_size", "Total capacity replicated to destination").labelled(&["bucket"]).gauge(stat.replication_stats.replicated_size as f64, &[bucket]));
        out.push(SampleFamily::new("bucket", "replication", "received_size", "Total capacity replicated to this instance").labelled(&["bucket"]).gauge(stat.replication_stats.replica_size as f64, &[bucket]));

        for (k, count) in &usage_info.object_sizes_histogram {
            out.push(SampleFamily::new(BUCKET_NAMESPACE, "objects", "histogram", "Total number of objects of different sizes in a bucket").labelled(&["bucket", "object_size"]).gauge(*count as f64, &[bucket, k]));
        }
        for (k, count) in &usage_info.object_versions_histogram {
            out.push(SampleFamily::new(BUCKET_NAMESPACE, "objects", "histogram", "Total number of versions of objects in a bucket").labelled(&["bucket", "object_versions"]).gauge(*count as f64, &[bucket, k]));
        }
    }
}

// collects storage metrics for s3.lite server in Prometheus specific format
// and sends to given channel
pub fn storage_metrics_prometheus(app: &AppState, out: &mut Vec<prom::Sample>) {
    let host = app.host_ports();
    let obj_layer = app.infra.object_layer();
    // Service not initialized yet
    let Some(obj_layer) = obj_layer else { return };

    let server = s3lite_rt::block_on(get_local_server_property(
        app,
        host.node.endpoints(),
        Some(host.node.local_node_name().as_str()),
        true,
    ));

    let (online_disks, offline_disks) = get_online_offline_disks_stats(&server.disks);
    let total_disks = offline_disks.merge(&online_disks);

    // Report total capacity
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "capacity_raw", "total", "Total capacity online in current s3.lite server instance").gauge(get_total_capacity(&server.disks) as f64, &[]));

    // Report total capacity free
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "capacity_raw_free", "total", "Total free capacity online in current s3.lite server instance").gauge(get_total_capacity_free(&server.disks) as f64, &[]));

    let sinfo = s3lite_rt::block_on(obj_layer.storage_info(&GLOBAL_CONTEXT, true));

    // Report total usable capacity
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "capacity_usable", "total", "Total usable capacity online in current s3.lite server instance").gauge(get_total_usable_capacity(&server.disks, &sinfo) as f64, &[]));

    // Report total usable capacity free
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "capacity_usable_free", "total", "Total free usable capacity online in current s3.lite server instance").gauge(get_total_usable_capacity_free(&server.disks, &sinfo) as f64, &[]));

    // s3.lite Offline Disks per node
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "disks", "offline", "Total number of offline drives in current s3.lite server instance").gauge(offline_disks.sum() as f64, &[]));

    // s3.lite Total Disks per node
    out.push(SampleFamily::new(SRV_NAMESPACE.get(), "drives", "total", "Total number of drives for current s3.lite server instance").gauge(total_disks.sum() as f64, &[]));

    for disk in &server.disks {
        // Total disk usage by the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "used", "Total disk storage used on the drive").labelled(&["disk"]).gauge(disk.used_space as f64, &[&disk.drive_path]));

        // Total available space in the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "available", "Total available space left on the drive").labelled(&["disk"]).gauge(disk.available_space as f64, &[&disk.drive_path]));

        // Total storage space of the disk
        out.push(SampleFamily::new(DISK_NAMESPACE, "storage", "total", "Total space on the drive").labelled(&["disk"]).gauge(disk.total_space as f64, &[&disk.drive_path]));
    }
}

/// The legacy endpoint serves the default registry: init_metrics registered the server collector, the request duration
/// histogram and the version info there, the registry adds the process collector.
pub fn metrics_legacy_scrape() -> Result<Vec<u8>> {
    let mfs = s3lite_rt::blocking(|| prom::prometheus::default_registry().gather());
    prom::encode_text(&mfs).map_err(anyhow::Error::from)
}

/// Whether the request carries a bearer token that a metrics scrape may use: the token must be a prometheus token of
/// a user that IAM allows to scrape. The error is the answer to give.
pub async fn metrics_authorize(auth: &AuthCtx<'_>, ctx: &Ctx, request_head: &ReqHead) -> std::result::Result<(), APIError> {
    let denied = || to_admin_api_err(ctx, anyhow::Error::new(AuthTokenError::Authentication));
    let (claims, groups, owner) = auth.iam.request_auth.metrics_request_authenticate(auth, ctx, request_head).await.map_err(|_| denied())?;
    let Some(claims) = claims.filter(|token_claims| crate::cmd::issuer_is(&token_claims.map_claims, "prometheus")) else {
        return Err(denied());
    };
    let cred = auth::Credentials {
        access_key: claims.access_key.clone(),
        claims: claims.map().into_iter().collect(),
        groups: groups,
        ..Default::default()
    };
    // For authenticated users apply IAM policy.
    let allowed = auth.iam
        .iam_sys
        .is_allowed(policy::Args {
            account_name: cred.access_key.clone(),
            groups: cred.groups.clone(),
            action: policy::Action::from(policy::PROMETHEUS_ADMIN_ACTION),
            condition_values: get_condition_values(auth.iam, request_head, "", &cred),
            is_owner: owner,
            claims: cred.claims.clone(),
            ..Default::default()
        })
        .await;
    if allowed { Ok(()) } else { Err(denied()) }
}
