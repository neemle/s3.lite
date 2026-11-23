use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::pkg::net as xnet;
use crate::pkg::policy;
use crate::cmd::rest_kit::{
    AdminCall, AdminErr, AdminResult, Frame, RestReq, StreamKind, StreamOut, chunk_frames,
    json_line, ok_json_line, pump, set_header, stream_reply,
};
use s3lite_time::Timestamp;
use crate::admin_types;
use crate::internal::{auth, dsync, grid, logger};
use chrono::{DateTime, Utc};
use s3lite_services::cmd::get_local_background_heal_status;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use bytes::Bytes;
use crate::domain::kernel::units;
use crate::admin_types::logger::log;
use std::sync::LazyLock;
use xxhash_rust::xxh3::xxh3_64;
use crate::s3_client::pkg::set;
use crate::cmd::admin_handlers::constants::OPERATION_TIMEOUT;
use crate::cmd::admin_handlers::params_heal::erasure_server_pools;
use crate::cmd::admin_handlers::info_fetch::{fetch_kms_status, fetch_lambda_info, fetch_logger_info};
use crate::cmd::admin_handlers::object_layer_info::ObjectLayerInfo;

/// The encoder of the stream of a drive speed test: every result is a line, the filler is an empty result.
pub(crate) fn drive_speed_frames() -> impl FnMut(Frame<admin_types::DriveSpeedTestResult>) -> Option<Bytes> {
    let empty: Bytes = json_line(&admin_types::DriveSpeedTestResult::default()).unwrap_or_default().into();
    move |frame| match frame {
        Frame::Idle => Some(empty.clone()),
        Frame::Item(result) => json_line(&result).map(Bytes::from),
    }
}

/// What runs when the speed test is over: Go runs the prefix clear first and the bucket delete after it (LIFO defers), so
/// both happen in one task, in that order.
pub(crate) async fn cleanup_object_perf_bucket(app: &'static AppState, object_api: Arc<dyn ObjectLayer>, bucket: String, no_clear: bool, drop_perf_bucket: bool) {
    if !no_clear {
        let prefix = SPEED_TEST.to_string() + SLASH_SEPARATOR;
        let _ = ObjectLayer::delete_object(&*object_api, &Ctx::background(), &bucket, &prefix, ObjectOptions { delete_prefix: true, ..Default::default() }).await;
    }
    if drop_perf_bucket {
        delete_object_perf_bucket(&app.repl, &*object_api).await;
    }
}

pub(crate) async fn make_object_perf_bucket(app: &'static AppState, ctx: &Ctx, object_api: &dyn ObjectLayer, bucket_name: &str) -> Result<bool> {
    let replication = &app.repl;
    let mut bucket_exists = false;
    if let Err(error) = object_api.make_bucket(ctx, bucket_name, MakeBucketOptions { versioning_enabled: replication.site_replication_sys.is_enabled(), ..Default::default() }).await {
        if s3lite_errkit::find::<_, BucketExists>(&error).is_none() {
            // Only BucketExists error can be ignored.
            return Err(error);
        }
        bucket_exists = true;
    }

    if replication.site_replication_sys.is_enabled() {
        let config_data = br#"<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>speedtest/*</Prefix></ExcludedPrefixes></VersioningConfiguration>"#.to_vec();
        app.buckets.bucket_metadata_sys.update(ctx, bucket_name, BUCKET_VERSIONING_CONFIG, config_data).await?;
    }

    Ok(bucket_exists)
}

pub(crate) async fn delete_object_perf_bucket(repl: &'static ReplState, object_api: &dyn ObjectLayer) {
    // Go ignores the DeleteBucket result here.
    let _ = object_api.delete_bucket(&Ctx::background(), GLOBAL_OBJECT_PERF_BUCKET, DeleteBucketOptions {
        force: true,
        sr_delete_op: get_sr_bucket_delete_op(repl.site_replication_sys.is_enabled()),
        ..Default::default()
    }).await;
}

pub(crate) fn validate_obj_perf_options(_ctx: &Ctx, storage_info: &admin_types::StorageInfo, concurrent: i64, size: i64, autotune: bool) -> (bool, bool, String) {
    let capacity_needed: u64 = (concurrent * size) as u64;
    let capacity = get_total_usable_capacity_free(&storage_info.disks, storage_info);

    if capacity < capacity_needed {
        return (false, false, format!("not enough usable space available to perform speedtest - expected {}, got {}",
            units::ibytes(capacity_needed), units::ibytes(capacity)));
    }

    // Verify if we can employ autotune without running out of capacity,
    // if we do run out of capacity, make sure to turn-off autotuning
    // in such situations.
    if autotune {
        let new_concurrent = concurrent + (concurrent + 1) / 2;
        let auto_tuned_capacity_needed = (new_concurrent * size) as u64;
        if capacity < auto_tuned_capacity_needed {
            // Turn-off auto-tuning if next possible concurrency would reach beyond disk capacity.
            return (true, false, String::new());
        }
    }

    (true, autotune, String::new())
}

// Returns true if the admin_types.TraceInfo should be traced,
// false if certain conditions are not met.
// - input entry is not of the type *admin_types.TraceInfo*
// - errOnly entries are to be traced, not status code 2xx, 3xx.
// - admin_types.TraceInfo type is asked by opts
pub(crate) fn should_trace(trc_info: &admin_types::TraceInfo, options: &admin_types::ServiceTraceOpts) -> bool {
    // Reject all unwanted types.
    let want = options.trace_types();
    if !want.includes(trc_info.trace_type) {
        return false;
    }

    let http = trc_info.http.as_ref().filter(|_| trc_info.trace_type.overlaps(admin_types::TRACE_INTERNAL | admin_types::TRACE_S3));

    // Check latency...
    if options.threshold > Duration::ZERO && trc_info.duration < options.threshold {
        return false;
    }

    // Check internal path
    let is_internal = http.is_some_and(|http| has_prefix(&http.req_info.path, &(SYS_RESERVED_BUCKET_PATH.to_string() + SLASH_SEPARATOR)));
    if is_internal && !options.internal {
        return false;
    }

    // Filter non-errors.
    !(options.only_errors && http.is_some_and(|http| http.resp_info.status_code < 400))
}

/// The trace options of a request (the query parameters).
pub fn extract_trace_options(form: impl Fn(&str) -> String) -> (admin_types::ServiceTraceOpts, Result<()>) {
    let mut options = admin_types::ServiceTraceOpts::default();
    if let Err(error) = options.parse_form(&form) {
        return (options, Err(error));
    }
    (options, Ok(()))
}

/// The log kinds a client asks for with the `logType` parameter; all of them when it names none.
pub fn console_log_kind(log_type: &str) -> admin_types::LogMask {
    admin_types::LogKind::from(log_type.to_uppercase()).log_mask()
}

/// Converts the console log entries of this node into the lines of the stream until the context ends.
pub(crate) fn spawn_console_encoder(ctx: Ctx, node: String, kind: admin_types::LogMask, mut entries: mpsc::Receiver<log::Info>, encoded_tx: mpsc::Sender<Vec<u8>>) {
    tokio::spawn(async move {
        loop {
            let entry = tokio::select! {
                () = ctx.cancelled() => return,
                entry = entries.recv() => match entry {
                    Some(entry) => entry,
                    None => return,
                },
            };
            if !entry.send_log(&node, kind) {
                continue;
            }
            let line = json_line(&entry).expect("a log entry is plain data");
            tokio::select! {
                () = ctx.cancelled() => return,
                _ = encoded_tx.send(line) => {}
            }
        }
    });
}

pub(crate) async fn get_pools_info(object_api: &Arc<dyn ObjectLayer>, ctx: &Ctx, all_disks: &[admin_types::Disk]) -> HashMap<i64, HashMap<i64, admin_types::ErasureSetInfo>> {
    let pools = erasure_server_pools(object_api.as_ref());
    let mut pools_info: HashMap<i64, HashMap<i64, admin_types::ErasureSetInfo>> = HashMap::new();
    for disk in all_disks.iter() {
        let sets = pools_info.entry(disk.pool_index as i64).or_default();
        let mut erasure_set = match sets.get(&(disk.set_index as i64)) {
            Some(known) => known.clone(),
            None => erasure_set_with_usage(pools, ctx, disk).await,
        };
        erasure_set.raw_capacity += disk.total_space;
        erasure_set.raw_usage += disk.used_space;
        if disk.healing {
            erasure_set.heal_disks = 1;
        }
        sets.insert(disk.set_index as i64, erasure_set);
    }
    pools_info
}

/// The erasure set of a drive, with the object counts and the usage of its data usage cache.
async fn erasure_set_with_usage(pools: &dyn ObjectLayer, ctx: &Ctx, disk: &admin_types::Disk) -> admin_types::ErasureSetInfo {
    let mut erasure_set = admin_types::ErasureSetInfo { id: disk.set_index, ..Default::default() };
    let mut cache = DataUsageCache::default();
    let set = pools.erasure_set(disk.pool_index as usize, disk.set_index as usize).expect("the erasure set of a drive of the server");
    // A set that has no data usage cache yet reports no usage.
    let _ = cache.load(&ctx.to_token(), set, DATA_USAGE_CACHE_NAME).await;
    let data_usage_info = cache.dui(DATA_USAGE_ROOT, &[]);
    erasure_set.objects_count = data_usage_info.objects_total_count;
    erasure_set.versions_count = data_usage_info.versions_total_count;
    erasure_set.delete_markers_count = data_usage_info.delete_markers_total_count;
    erasure_set.usage = data_usage_info.objects_total_size;
    erasure_set
}

/// The status of the LDAP identity provider, when it is enabled.
fn ldap_status(iam: &'static IamState) -> admin_types::LDAP {
    let mut ldap = admin_types::LDAP::default();
    let ldap_cfg = iam.iam_sys.ldap_config().read().clone();
    if !ldap_cfg.enabled() {
        return ldap;
    }
    ldap.status = match ldap_cfg.ldap.open_connection() {
        Err(_err) => admin_types::ITEM_OFFLINE.to_string(),
        Ok(mut ldap_conn) => {
            // Close ldap connection to avoid leaks.
            let _ = ldap_conn.close();
            admin_types::ITEM_ONLINE.to_string()
        }
    };
    ldap
}

/// The properties of this server and of its peers.
async fn all_server_properties(app: &'static AppState, ctx: &Ctx, host: Option<&str>, metrics: bool) -> Vec<admin_types::ServerProperties> {
    let endpoints_snap = app.host_ports().node.endpoints();
    let local = get_local_server_property(app, endpoints_snap, host, metrics).await;
    let mut servers = app.notify.notification_sys.server_info(ctx, metrics).await;
    servers.push(local);
    servers
}

async fn kms_status_within_timeout(host: HostPorts<'static>, ctx: &Ctx) -> Vec<admin_types::KMS> {
    let kms_ctx = ctx.with_timeout(OPERATION_TIMEOUT);
    let kms_status = fetch_kms_status(host, &kms_ctx).await;
    kms_ctx.cancel();
    kms_status
}

/// The info of the cluster; `host` is the host the caller asked (the name of the local server when it is absent).
pub(crate) async fn get_server_info(app: &'static AppState, ctx: &Ctx, pools: bool, metrics: bool, host: Option<&str>) -> admin_types::InfoMessage {
    let ldap = ldap_status(&app.iam);
    let (log, audit) = fetch_logger_info(ctx).await;

    // Get the notification target info
    let notify_target = fetch_lambda_info(&app.notify);

    let servers = all_server_properties(app, ctx, host, metrics).await;
    let layer = match app.infra.object_layer() {
        Some(object_api) => ObjectLayerInfo::gather(ctx, &object_api, &servers, pools).await,
        None => ObjectLayerInfo::initializing(),
    };
    let kms_status = kms_status_within_timeout(app.host_ports(), ctx).await;
    let services = admin_types::Services { ldap, logger: log, audit, notifications: notify_target, kms_status, ..Default::default() };

    admin_types::InfoMessage {
        mode: layer.mode.to_string(),
        domain: app.host_ports().node.domain_names(),
        region: app.host_ports().site.snapshot().region(),
        sqsarn: app.notify.event_notifier.get_arn_list(),
        deployment_id: app.host_ports().node.deployment_id(),
        buckets: layer.data.buckets,
        objects: layer.data.objects,
        versions: layer.data.versions,
        delete_markers: layer.data.delete_markers,
        usage: layer.data.usage,
        services,
        backend: layer.backend,
        servers,
        pools: layer.pools,
        ..Default::default()
    }
}
