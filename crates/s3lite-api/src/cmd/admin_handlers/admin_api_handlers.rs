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
use crate::cmd::admin_handlers::constants::{HEAL_KEEP_ALIVE, MAX_HEAL_BODY_SIZE};
use crate::cmd::admin_handlers::params_heal::{extract_heal_init_params, force_unlock_lockers, get_aggregated_background_heal_state, parse_metrics_params, parse_top_locks_count, peer_service_result, service_action_signal, signal_after_reply, top_lock_entries};
use crate::cmd::admin_handlers::service_peer_result::ServicePeerResult;
use crate::cmd::admin_handlers::service_result::ServiceResult;
use crate::cmd::admin_handlers::metrics_stream::MetricsStream;
use crate::cmd::admin_handlers::heal_init_params::HealInitParams;
use crate::cmd::admin_handlers::heal_resp::HealResp;
use crate::cmd::admin_handlers::heal_stream::HealStream;

impl AdminAPIHandlers {
/// Whether the cluster runs on several nodes.
    pub(crate) fn dist_erasure(&self) -> bool {
        self.host.node.is_dist_erasure()
    }

/// The name of this node in replies ("127.0.0.1" when it has none).
    pub(crate) fn local_host_name(&self) -> String {
        Some(self.host.node.local_node_name()).filter(|name| !name.is_empty()).unwrap_or_else(|| "127.0.0.1".to_string())
    }

// ServerUpdateV2Handler - POST /api/v1/update?updateURL={updateURL}
    // ----------
    // Retained for Admin API compatibility. s3.lite has no in-place update: it always answers MethodNotAllowed.
    pub async fn server_update_v2_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::SERVER_UPDATE_ADMIN_ACTION).await?;
        Err(call.fail(ERR_METHOD_NOT_ALLOWED))
    }
}

impl AdminAPIHandlers {
/// The action of the request (`action` variable) with its signal; an unknown action is a malformed request.
    pub(super) fn service_request(&self, call: &AdminCall) -> std::result::Result<(admin_types::ServiceAction, ServiceSignal, policy::AdminAction), AdminErr> {
        let action = call.form("action");
        service_action_signal(&action).ok_or_else(|| {
            admin_log_if(&call.ctx, &anyhow!("Unrecognized service action {} requested", action), &[logger::ERROR_KIND]);
            call.fail(ERR_MALFORMED_POST_REQUEST)
        })
    }

/// Does what the signal asks of this node: freezes or unfreezes the S3 calls, or restarts/stops the process once the
    /// reply is on its way.
    pub(super) fn apply_service(&self, signal: ServiceSignal, dry_run: bool) {
        match signal {
            ServiceFreeze => self.app.life.freeze_services(),
            ServiceUnFreeze => self.app.life.unfreeze_services(),
            ServiceRestart | ServiceStop if !dry_run => signal_after_reply(&self.app.life, signal),
            _ => {}
        }
    }
}

impl AdminAPIHandlers {
// ServiceV2Handler - POST /api/v1/service/{action}
    // ----------
    // Supports following actions:
    // - restart (restarts all the s3.lite instances in a setup)
    // - stop (stops all the s3.lite instances in a setup)
    // - freeze (freezes all incoming S3 API calls)
    // - unfreeze (unfreezes previously frozen S3 API calls)
    //
    // This newer API now returns back status per remote peer and local regarding
    // if a "restart/stop" was successful or not. Service signal now supports
    // a dry-run that helps skip the nodes that may have hung drives. By default
    // restart/stop will ignore the servers that are hung on drives. You can use
    // 'force' param to force restart even with hung drives if needed.
    pub async fn service_v2_handler(&self, call: AdminCall) -> AdminResult {
        let dry_run = call.form("dry-run") == "true";
        let (act, signal, allowed) = self.service_request(&call)?;
        call.auth(allowed).await?;
        let exec_at = (signal == ServiceRestart).then(|| Timestamp::now() + chrono::Duration::from_std(RESTART_UPDATE_DELAY).unwrap_or_default());
        let process = signal == ServiceRestart || signal == ServiceStop;
        // Notify all other s3.lite peers signal service.
        let mut results = Vec::new();
        if process {
            results.push(ServicePeerResult { host: self.local_host_name(), waiting_drives: waiting_drives_node(&self.app.infra).await, ..Default::default() });
        }
        if self.dist_erasure() {
            let nerrs = self.app.notify.notification_sys.signal_service_v2(signal, dry_run, exec_at).await;
            results.extend(nerrs.iter().map(|nerr| peer_service_result(nerr, process)));
        }
        let response = call.ok_json(&ServiceResult { action: act, dry_run: dry_run, results: results });
        // Reply to the client before restarting, stopping s3.lite server.
        self.apply_service(signal, dry_run);
        response
    }
}

impl AdminAPIHandlers {
// StorageInfoHandler - GET /api/v1/storage
    // ----------
    // Get server information
    pub async fn storage_info_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::STORAGE_INFO_ADMIN_ACTION).await?;
        let mut storage_info = object_api.storage_info(&call.ctx, true).await;
        // Collect any disk healing.
        let (healing, _) = get_aggregated_background_heal_state(self.app, &call.ctx, None).await;
        let heal_disks: HashSet<String> = healing.heal_disks.iter().cloned().collect();
        // find all disks which belong to each respective endpoints
        for disk in storage_info.disks.iter_mut().filter(|disk| heal_disks.contains(&disk.endpoint)) {
            disk.healing = true;
        }
        // Reply with storage information (across nodes in a distributed setup) as json.
        call.ok_json(&storage_info)
    }

// MetricsHandler - GET /api/v1/metrics
    // ----------
    // Get realtime server metrics
    pub(crate) async fn metrics_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::SERVER_INFO_ADMIN_ACTION).await?;
        let params = parse_metrics_params(|key| call.form(key));
        let mut ticker = tokio::time::interval(params.interval);
        ticker.tick().await; // Go's ticker first fires after one interval
        let state = MetricsStream { app: self.app, ctx: call.ctx.clone(), left: params.n, params, ticker, first: true };
        let stream = futures::stream::unfold(state, MetricsStream::next);
        let mut resp = axum::response::Response::new(axum::body::Body::from_stream(futures::StreamExt::fuse(stream)));
        super::super::rest_kit::set_header(&mut resp, "content-type", &MIME_JSON.to_string());
        Ok(resp)
    }

// DataUsageInfoHandler - GET /api/v1/usage?capacity={true}
    // ----------
    // Get server/cluster data usage info
    pub async fn data_usage_info_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::DATA_USAGE_INFO_ADMIN_ACTION).await?;
        let mut data_usage_info = load_data_usage_from_backend(&call.ctx.to_token(), object_api.clone()).await.map_err(|error| call.fail_err(&error))?;
        // Get capacity info when asked.
        if call.form("capacity") == "true" {
            let sinfo = object_api.storage_info(&call.ctx, false).await;
            data_usage_info.total_capacity = get_total_usable_capacity(&sinfo.disks, &sinfo);
            data_usage_info.total_free_capacity = get_total_usable_capacity_free(&sinfo.disks, &sinfo);
            data_usage_info.total_used_capacity = data_usage_info.total_capacity.saturating_sub(data_usage_info.total_free_capacity);
        }
        call.ok_json(&data_usage_info)
    }
}

impl AdminAPIHandlers {
// ForceUnlockHandler force unlocks requested resource
    pub async fn force_unlock_handler(&self, call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::FORCE_UNLOCK_ADMIN_ACTION).await?;
        let lockers = force_unlock_lockers(object_api.as_ref());
        let resources = call.form("paths").split(',').filter(|path| !path.is_empty()).map(std::string::ToString::to_string).collect();
        let args = dsync::LockArgs { resources: resources, ..Default::default() };
        for locker in lockers.iter() {
            let _ = locker.force_unlock(call.ctx.to_token().clone(), args.clone()).await; // Go ignores the returned error
        }
        call.ok()
    }

// TopLocksHandler Get list of locks in use
    pub async fn top_locks_handler(&self, call: AdminCall) -> AdminResult {
        call.auth(policy::TOP_LOCKS_ADMIN_ACTION).await?;
        // by default list only top 10 entries
        let count = parse_top_locks_count(&call.form("count")).map_err(|err| call.fail_err(&Error::from(err)))?;
        let stale = call.form("stale") == "true"; // list also stale locks
        let peer_locks = self.app.notify.notification_sys.get_locks(&call.ctx, &call.head.host).await;
        let mut top_locks = top_lock_entries(&peer_locks, stale);
        // Marshal API response upto requested count.
        if count > 0 {
            top_locks.truncate(count);
        }
        // Go: no entry leaves the slice nil, which encoding/json writes as `null`.
        if top_locks.is_empty() {
            return call.ok_bytes(b"null".to_vec());
        }
        // Reply with the locks (across nodes in a distributed setup) as json.
        call.ok_json(&top_locks)
    }
}

impl AdminAPIHandlers {
/// The reply to a heal call that names no token while a heal runs on the path: the token of the running heal.
    pub(super) fn running_heal(&self, call: &AdminCall, hip: &HealInitParams, heal_path: &str) -> Option<AdminResult> {
        if !hip.client_token.is_empty() || hip.force_start || hip.force_stop {
            return None;
        }
        let (nh, _) = self.app.heal.all_heal_state().get_heal_sequence(heal_path);
        let nh = nh.filter(|nh| !nh.has_ended() && !nh.mutex.read().current_status.items.is_empty())?;
        let mut client_token = nh.client_token.clone();
        if self.dist_erasure() {
            client_token = format!("{}{}{}", nh.client_token, get_key_separator(), get_proxy_endpoint_local_index(&self.host.node.proxy_endpoints()));
        }
        // Client token not specified but a heal sequence exists on a path, send the token back to client.
        Some(call.ok_json(&admin_types::HealStartSuccess { client_token: client_token, client_address: nh.client_address.clone(), start_time: nh.start_time, ..Default::default() }))
    }

/// The reply to a heal call with a client token: the status records of the running heal.
    pub(super) fn heal_status(&self, call: &AdminCall, hip: &HealInitParams, heal_path: &str) -> Option<AdminResult> {
        // A token comes without the flags that start or stop a heal (the parameters refuse the two together).
        if hip.client_token.is_empty() {
            return None;
        }
        // Since clientToken is given, fetch heal status from running heal sequence.
        let (resp_bytes, err_code) = self.app.heal.all_heal_state().pop_heal_status_json(heal_path, &hip.client_token);
        Some(if err_code != ERR_NONE { Err(call.fail(err_code)) } else { call.ok_bytes(resp_bytes) })
    }

/// Starts (or stops) the heal in the background; the result arrives on the channel. Starting can take long when it
    /// force-starts, which is why the caller keeps the connection alive.
    pub(super) fn start_heal(&self, call: &AdminCall, hip: HealInitParams, object_api: Arc<dyn ObjectLayer>) -> mpsc::Receiver<HealResp> {
        let (resp_tx, resp_ch) = mpsc::channel::<HealResp>(1);
        let (app, heal_path) = (self.app, path_join(&[&hip.bucket, &hip.obj_prefix]));
        if hip.force_stop {
            tokio::spawn(async move {
                let (resp_bytes, api_err) = app.heal.all_heal_state().stop_heal_sequence(app.host_ports(), &heal_path).await;
                let _ = resp_tx.send(HealResp { resp_bytes, api_err, ..Default::default() }).await;
            });
        } else {
            // No token: the call that has a token was answered with the status of its heal.
            let source = call.head.source_ip();
            let nh = new_heal_sequence(app, GLOBAL_CONTEXT.clone(), HealSequenceRequest { bucket: &hip.bucket, obj_prefix: &hip.obj_prefix, client_addr: &source, heal_options: hip.hs.clone(), force_start: hip.force_start });
            tokio::spawn(async move {
                let (resp_bytes, api_err, err_body) = app.heal.all_heal_state().launch_new_heal_sequence(app.host_ports(), nh, object_api).await;
                let _ = resp_tx.send(HealResp { resp_bytes, api_err, err_body }).await;
            });
        }
        resp_ch
    }

/// Waits for the result of the heal start: the reply when it comes within the keep-alive time, a stream of filler bytes
    /// that ends with it otherwise.
    pub(crate) async fn heal_reply(&self, call: &AdminCall, mut receiver: mpsc::Receiver<HealResp>, keep_alive: Duration) -> AdminResult {
        let mut ticker = tokio::time::interval(keep_alive);
        ticker.tick().await; // Go's ticker first fires after one interval
        tokio::select! {
            () = call.ctx.cancelled() => Err(call.fail(ERR_CLIENT_DISCONNECTED)),
            _ = ticker.tick() => {
                // Start writing response to client: 200 OK, as an event stream
                let state = HealStream { rx: receiver, ticker, ctx: call.ctx.clone(), path: call.request.uri.path().to_string(), deployment_id: call.app.host_ports().node.deployment_id(), first: true, done: false };
                let stream = futures::stream::unfold(state, HealStream::next);
                let mut resp = axum::response::Response::new(axum::body::Body::from_stream(futures::StreamExt::fuse(stream)));
                for (name, value) in [("content-type", "text/event-stream"), ("cache-control", "no-cache"), ("x-accel-buffering", "no")] {
                    super::super::rest_kit::set_header(&mut resp, name, value);
                }
                Ok(resp)
            }
            hr = receiver.recv() => match hr {
                None => call.ok(),
                Some(hr) if hr.api_err == *NO_ERROR => call.ok_bytes(hr.resp_bytes),
                Some(hr) => Err(call.fail_api(hr.error())),
            },
        }
    }

// HealHandler - POST /api/v1/heal[/{bucket}[/{prefix}]]
    // -----------
    // Start heal processing and return heal status items.
    //
    // On a successful heal sequence start, a unique client token is
    // returned. Subsequent requests to this endpoint providing the client
    // token will receive heal status records from the running heal
    // sequence.
    //
    // If no client token is provided, and a heal sequence is in progress
    // an error is returned with information about the running heal
    // sequence. However, if the force-start flag is provided, the server
    // aborts the running heal sequence and starts a new one.
    pub async fn heal_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::HEAL_ADMIN_ACTION).await?;
        let body = call.body(MAX_HEAL_BODY_SIZE).await?;
        let mut hip = extract_heal_init_params(&call.vars, &call.request, &body, object_api.sys_dirs()).map_err(|code| call.fail(code))?;
        // Analyze the heal token and route the request accordingly
        let (token, proxied) = call.proxy_by_token(&hip.client_token, body, false).await;
        if let Some(response) = proxied {
            return Ok(response);
        }
        // if request was not successful, try this server locally if token is not found the call will fail anyways. if
        // token is empty try this server to generate a new token.
        hip.client_token = token;
        let heal_path = path_join(&[&hip.bucket, &hip.obj_prefix]);
        if let Some(reply) = self.running_heal(&call, &hip, &heal_path).or_else(|| self.heal_status(&call, &hip, &heal_path)) {
            return reply;
        }
        let resp_ch = self.start_heal(&call, hip, object_api);
        // Due to the force-starting functionality, the Launch call can take a long time - to keep the connection alive, we
        // start sending whitespace
        self.heal_reply(&call, resp_ch, HEAL_KEEP_ALIVE).await
    }
}
