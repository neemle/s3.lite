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
use crate::cmd::admin_handlers::constants::{MGMT_BUCKET, MGMT_CLIENT_TOKEN, MGMT_FORCE_START, MGMT_FORCE_STOP, MGMT_PREFIX};
use crate::cmd::admin_handlers::service_peer_result::ServicePeerResult;
use crate::cmd::admin_handlers::metrics_params::MetricsParams;
use crate::cmd::admin_handlers::lock_table::LockTable;
use crate::cmd::admin_handlers::heal_init_params::HealInitParams;

/// Hands the signal to the process loop once the reply is on its way.
pub(crate) fn signal_after_reply(life: &'static LifeState, signal: ServiceSignal) {
    tokio::spawn(async move {
        let _ = life.service_signal_ch.send(signal).await;
    });
}

/// The erasure server pools under the object layer: the boot installs no other object layer.
pub(crate) fn erasure_server_pools(object_api: &dyn ObjectLayer) -> &dyn ObjectLayer {
    object_api
}

/// The signal of a service action and the admin action that allows it; `None` for an action nobody knows.
pub fn service_action_signal(action: &str) -> Option<(admin_types::ServiceAction, ServiceSignal, policy::AdminAction)> {
    let act = admin_types::ServiceAction::from(action);
    let (signal, allowed) = if act == admin_types::SERVICE_ACTION_RESTART {
        (ServiceRestart, policy::SERVICE_RESTART_ADMIN_ACTION)
    } else if act == admin_types::SERVICE_ACTION_STOP {
        (ServiceStop, policy::SERVICE_STOP_ADMIN_ACTION)
    } else if act == admin_types::SERVICE_ACTION_FREEZE {
        (ServiceFreeze, policy::SERVICE_FREEZE_ADMIN_ACTION)
    } else if act == admin_types::SERVICE_ACTION_UNFREEZE {
        (ServiceUnFreeze, policy::SERVICE_FREEZE_ADMIN_ACTION)
    } else {
        return None;
    };
    Some((act, signal, allowed))
}

/// The result of a peer for a restart or stop: the drives it waits for when it says so, its error otherwise.
pub fn peer_service_result(nerr: &NotificationPeerErr, process: bool) -> ServicePeerResult {
    let host = nerr.host.string();
    let waiting = nerr.err.as_ref().filter(|_| process).and_then(|error| serde_json::from_str::<HashMap<String, admin_types::DiskMetrics>>(&error.to_string()).ok());
    match waiting {
        Some(waiting_drives) => ServicePeerResult { host: host, waiting_drives: waiting_drives, ..Default::default() },
        None => ServicePeerResult { host: host, err: nerr.err.as_ref().map(|error| error.to_string()).unwrap_or_default(), ..Default::default() },
    }
}

/// The non-empty entries of a comma separated list (none when the list starts with an empty entry).
fn comma_set(list: &str) -> HashSet<String> {
    if list.starts_with(',') {
        return HashSet::new();
    }
    list.split(',').filter(|k| !k.is_empty()).map(std::string::ToString::to_string).collect()
}

/// Reads the query of the metrics call; `form` answers the value of a query parameter ("" when absent).
pub fn parse_metrics_params(form: impl Fn(&str) -> String) -> MetricsParams {
    metrics_params_of(&form)
}

/// The query of the metrics call, whatever answers it (one instance of the closures below).
fn metrics_params_of(form: &dyn Fn(&str) -> String) -> MetricsParams {
    const DEFAULT_METRICS_INTERVAL: Duration = Duration::from_secs(1);
    let interval = s3lite_time::parse_duration(&form("interval")).ok().filter(|i| *i >= Duration::from_secs(1)).unwrap_or(DEFAULT_METRICS_INTERVAL);
    let n = form("n").parse::<i64>().ok().filter(|n| *n > 0).unwrap_or(i64::from(i32::MAX));
    let types = match form("types").parse::<u64>().unwrap_or(0) {
        0 => admin_types::METRICS_ALL,
        bits => admin_types::MetricType(bits),
    };
    let options = CollectMetricsOpts { hosts: comma_set(&form("hosts")), disks: comma_set(&form("disks")), job_id: form("by-jobID"), dep_id: form("by-depID") };
    MetricsParams {
        interval,
        n,
        types,
        by_disk: form("by-disk").eq_ignore_ascii_case("true"),
        by_host: form("by-host").eq_ignore_ascii_case("true"),
        opts: options,
    }
}

pub(crate) fn lri_to_lock_entry(lock: &LockRequesterInfo, now: Timestamp, resource: &str, server: &str) -> admin_types::LockEntry {
    let locked_at = DateTime::<Utc>::from_timestamp_nanos(lock.timestamp);
    admin_types::LockEntry {
        timestamp: Timestamp(locked_at),
        elapsed: (now - Timestamp(locked_at)).to_std().unwrap_or_default(),
        resource: resource.to_string(),
        server_list: vec![server.to_string()],
        source: lock.source.clone(),
        owner: lock.owner.clone(),
        id: lock.uid.clone(),
        quorum: lock.quorum,
        type_: if lock.writer { "WRITE" } else { "READ" }.to_string(),
        ..Default::default()
    }
}

pub fn top_lock_entries(peer_locks: &[Option<PeerLocks>], stale: bool) -> admin_types::LockEntries {
    let mut table = LockTable { now: Timestamp::now(), entries: HashMap::new() };
    for peer_lock in peer_locks.iter().flatten() {
        table.add_peer(peer_lock);
    }
    let mut lock_entries: admin_types::LockEntries = Default::default();
    for entry in table.entries.values() {
        if stale || entry.server_list.len() as i64 >= entry.quorum as i64 {
            lock_entries.push(entry.clone());
        }
    }
    lock_entries.sort(); // sort.Sort(lockEntries)
    lock_entries
}

/// The lockers of the first pool, which `ForceUnlockHandler` asks to release a lock.
pub(super) fn force_unlock_lockers(object_api: &dyn ObjectLayer) -> Vec<Arc<dyn dsync::NetLocker>> {
    erasure_server_pools(object_api).pool_lockers(0)
}

/// The number of locks `TopLocksHandler` lists: ten, or what the `count` parameter says.
pub fn parse_top_locks_count(count: &str) -> std::result::Result<usize, std::num::ParseIntError> {
    if count.is_empty() { Ok(10) } else { count.parse::<usize>() }
}

/// The bucket and the prefix a heal call names must be valid; a prefix needs its bucket.
fn check_heal_target(bucket: &str, obj_prefix: &str, sys_dirs: &SysDirs) -> std::result::Result<(), APIErrorCode> {
    if bucket.is_empty() {
        if !obj_prefix.is_empty() {
            // Bucket is required if object-prefix is given
            return Err(ERR_HEAL_MISSING_BUCKET);
        }
    } else if is_reserved_or_invalid_bucket(bucket, false, sys_dirs) {
        return Err(ERR_INVALID_BUCKET_NAME);
    }
    // empty prefix is valid.
    if !is_valid_object_prefix(obj_prefix) {
        return Err(ERR_INVALID_OBJECT_NAME);
    }
    Ok(())
}

// extractHealInitParams - Validates params for heal init API: the route variables, the query and the body (the heal
// options, which are ignored when a client token is given).
pub fn extract_heal_init_params(vars: &HashMap<String, String>, rest_request: &RestReq, body: &[u8], sys_dirs: &SysDirs) -> std::result::Result<HealInitParams, APIErrorCode> {
    let bucket = vars.get(MGMT_BUCKET).cloned().unwrap_or_default();
    let obj_prefix = vars.get(MGMT_PREFIX).cloned().unwrap_or_default();
    check_heal_target(&bucket, &obj_prefix, sys_dirs)?;
    let mut hip = HealInitParams {
        bucket,
        obj_prefix,
        client_token: rest_request.form(MGMT_CLIENT_TOKEN),
        force_start: rest_request.has_form(MGMT_FORCE_START),
        force_stop: rest_request.has_form(MGMT_FORCE_STOP),
        ..Default::default()
    };
    // Invalid request conditions:
    //
    //   Cannot have both forceStart and forceStop in the same
    //   request; If clientToken is provided, request can only be
    //   to continue receiving logs, so it cannot be start or
    //   stop;
    if (hip.force_start && hip.force_stop) || (!hip.client_token.is_empty() && (hip.force_start || hip.force_stop)) {
        return Err(ERR_INVALID_REQUEST);
    }
    // ignore body if clientToken is provided
    if hip.client_token.is_empty() {
        hip.hs = serde_json::from_slice::<admin_types::HealOpts>(body).map_err(|jerr| {
            admin_log_if(&GLOBAL_CONTEXT, &anyhow::Error::from(jerr), &[logger::ERROR_KIND]);
            ERR_REQUEST_BODY_PARSE
        })?;
    }
    Ok(hip)
}

// getAggregatedBackgroundHealState returns the heal state of disks.
// If no ObjectLayer is provided no set status is returned.
pub(crate) async fn get_aggregated_background_heal_state(app: &'static AppState, ctx: &Ctx, object_api: Option<Arc<dyn ObjectLayer>>) -> (admin_types::BgHealState, Result<()>) {
    let host = app.host_ports();
    // Get local heal status first
    let (bg_heal_states, ok) = get_local_background_heal_status(&app.heal, ctx, object_api).await;
    if !ok {
        return (bg_heal_states, Err(anyhow::Error::new(PeerError::ServerNotInitialized)));
    }
    if !host.node.is_dist_erasure() {
        return (bg_heal_states, Ok(()));
    }
    // Get heal status from other peers
    let (peers_heal_states, nerrs) = app.notify.notification_sys.background_heal_status(ctx).await;
    heal_state_of_cluster(ctx, bg_heal_states, (&peers_heal_states, &nerrs))
}

/// The heal state of the cluster: the state of this node with the states of the peers; an error when every peer failed
/// to report (a cluster without peers has none that reported).
pub(crate) fn heal_state_of_cluster(ctx: &Ctx, mut local: admin_types::BgHealState, (peers, nerrs): (&[admin_types::BgHealState], &[NotificationPeerErr])) -> (admin_types::BgHealState, Result<()>) {
    let failures: Vec<&Error> = nerrs.iter().filter_map(|nerr| nerr.err.as_ref()).collect();
    for error in &failures {
        admin_log_if(ctx, *error, &[]);
    }
    if failures.len() == nerrs.len() {
        return (admin_types::BgHealState::default(), Err(anyhow!("all remote servers failed to report heal status, cluster is unhealthy")));
    }
    local.merge(peers);
    (local, Ok(()))
}

/// The duration a network speed test runs for: the `duration` parameter, at least the minimum, in whole seconds.
pub fn net_perf_duration(raw: &str) -> Duration {
    let duration = s3lite_time::parse_duration(raw).unwrap_or(GLOBAL_NET_PERF_MIN_DURATION).max(GLOBAL_NET_PERF_MIN_DURATION);
    Duration::from_secs(duration.as_secs_f64().round() as u64)
}

/// Whether the caller may read and write the bucket: the two answers of the policy for GetObject and PutObject.
pub(crate) async fn is_allowed_rw_access(app: &'static AppState, call: &AdminCall, cred: &auth::Credentials, bucket_name: &str) -> (bool, bool) {
    (is_allowed_on_bucket(app, call, cred, policy::GET_OBJECT_ACTION, bucket_name).await, is_allowed_on_bucket(app, call, cred, policy::PUT_OBJECT_ACTION, bucket_name).await)
}

/// Whether the policy allows the caller the action on the bucket.
async fn is_allowed_on_bucket(app: &'static AppState, call: &AdminCall, cred: &auth::Credentials, action: policy::Action, bucket_name: &str) -> bool {
    app.iam.iam_sys.is_allowed(policy::Args {
        account_name: cred.access_key.clone(),
        groups: cred.groups.clone(),
        action,
        bucket_name: bucket_name.to_string(),
        condition_values: get_condition_values(&app.iam, &call.head, "", cred),
        is_owner: cred.access_key == app.iam.active_cred.read().access_key,
        object_name: "".to_string(),
        claims: cred.claims.clone(),
        ..Default::default()
    }).await
}

/// The parameters of the drive speed test of a request, with the defaults for what is missing or not a number.
pub fn drive_speed_test_opts(form: impl Fn(&str) -> String) -> admin_types::DriveSpeedTestOpts {
    admin_types::DriveSpeedTestOpts {
        serial: form("serial") == "true",
        block_size: form("blocksize").parse::<u64>().unwrap_or(4 * units::MIB as u64),
        file_size: form("filesize").parse::<u64>().unwrap_or(units::GIB as u64),
    }
}

/// The encoder of the stream of an object speed test: every result is a line; while the test has no result yet (or the last
/// one has no version) the filler is an empty result, afterwards the last result again.
pub(crate) fn object_speed_frames() -> impl FnMut(Frame<admin_types::SpeedTestResult>) -> Option<Bytes> {
    let empty: Bytes = json_line(&admin_types::SpeedTestResult::default()).unwrap_or_default().into();
    let mut last = empty.clone();
    move |frame| match frame {
        Frame::Idle => Some(last.clone()),
        Frame::Item(result) => json_line(&result).map(|encoded| {
            let line = Bytes::from(encoded);
            last = if result.version.is_empty() { empty.clone() } else { line.clone() };
            line
        }),
    }
}
