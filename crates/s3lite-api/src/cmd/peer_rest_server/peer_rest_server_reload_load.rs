use crate::cmd::*;
use crate::prelude::*;
use crate::internal::{grid, logger};
use s3lite_ctx::Ctx;
use crate::admin_types;
use s3lite_time::Timestamp;
use crate::cmd::metacache::Metacache;
use s3lite_services::cmd::get_local_background_heal_status;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::admin_types::logger::log;
use crate::internal::bucket::bandwidth;
use futures::FutureExt;
use crate::cmd::rest_kit::{
    PeerErr, RestReq, empty_reply, gob_bytes, gob_reply, keepalive_response, named, receiver_body,
};
use crate::domain::kernel::units;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use futures::future::{BoxFuture, FutureExt};
use http::StatusCode;
use s3lite_rpc_client::gob;
use std::sync::atomic::Ordering;
use crate::cmd::peer_rest_server::peer_log::{pools_of, waiting_drives_node};
use crate::cmd::peer_rest_server::peer_rest_server::PeerRESTServer;
use crate::cmd::peer_rest_server::signal_error::SignalError;

impl PeerRESTServer {
// SignalServiceHandler - signal service handler.
    pub(crate) async fn signal_service_handler(&self, vars: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        (grid::NoPayload::default(), self.apply_signal(vars).await)
    }

/// The remote error of a server that has no object layer yet.
    pub(super) fn not_initialized() -> Option<grid::RemoteErr> {
        grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized)))
    }

/// The signal a request carries, or the remote error that answers a request without a usable one.
    pub(super) fn requested_signal(vars: &grid::MSS) -> std::result::Result<i64, Option<grid::RemoteErr>> {
        let signal_string = vars.get_value(PEER_REST_SIGNAL);
        if signal_string.is_empty() {
            return Err(grid::new_remote_err_string("signal name is missing"));
        }
        signal_string.parse::<isize>().map(|signal| signal as i64).map_err(|err| grid::new_remote_err(Some(&anyhow::Error::from(err))))
    }

/// Waits until the time the request names (when it names one) before the signal is executed.
    pub(super) async fn wait_for_exec_at(vars: &grid::MSS) {
        let exec_at_text = vars.get_value(PEER_REST_EXEC_AT);
        if exec_at_text.is_empty() {
            return;
        }
        let exec_at = match s3lite_time::Timestamp::parse_rfc3339(&exec_at_text) {
            Ok(exec_at) => exec_at,
            Err(err) => {
                logger::log_if(&GLOBAL_CONTEXT, "signalservice", Some(&anyhow::Error::from(err)), &[]);
                Timestamp::now() + RESTART_UPDATE_DELAY
            }
        };
        let delay = exec_at.until_now();
        if delay > Duration::ZERO {
            tokio::time::sleep(delay).await;
        }
    }

pub(super) async fn apply_signal(&self, vars: &grid::MSS) -> Option<grid::RemoteErr> {
        let signal = match Self::requested_signal(vars) {
            Ok(signal) => signal,
            Err(remote_err) => return remote_err,
        };
        Self::wait_for_exec_at(vars).await;
        if signal == ServiceRestart as i64 || signal == ServiceStop as i64 {
            return self.restart_or_stop(signal, vars).await;
        }
        if signal == ServiceReloadDynamic as i64 {
            return self.reload_dynamic_config(vars).await;
        }
        if signal == ServiceFreeze as i64 {
            self.app.life.freeze_services();
        } else if signal == ServiceUnFreeze as i64 {
            self.app.life.unfreeze_services();
        } else {
            return grid::new_remote_err(Some(&anyhow::Error::new(SignalError::UnsupportedSignal)));
        }
        None
    }

/// A restart or stop is refused while drives are hung (the waiting drives are the error), and only announced by a dry run.
    pub(super) async fn restart_or_stop(&self, signal: i64, vars: &grid::MSS) -> Option<grid::RemoteErr> {
        let dry_run = vars.get_value("dry-run") == "true"; // This is only supported for `restart/stop`
        let waiting_disks = waiting_drives_node(&self.app.infra).await;
        if !waiting_disks.is_empty() {
            let buffer = gojson::to_vec(&waiting_disks).expect("the metrics of the waiting drives are plain data that encode as JSON");
            return grid::new_remote_err_string(&String::from_utf8_lossy(&buffer));
        }
        if !dry_run {
            let service_signal = if signal == ServiceRestart as i64 { ServiceRestart } else { ServiceStop };
            let _ = self.app.life.service_signal_ch.send(service_signal).await;
        }
        None
    }

pub(super) async fn reload_dynamic_config(&self, vars: &grid::MSS) -> Option<grid::RemoteErr> {
        let Some(object_api) = self.app.infra.object_layer() else {
            return Self::not_initialized();
        };
        let server_config = match get_valid_config_with(self.app, &*object_api).await {
            Ok(server_config) => server_config,
            Err(err) => return grid::new_remote_err(Some(&err)),
        };
        let sub_sys = vars.get_value(PEER_REST_SUB_SYS);
        // Apply dynamic values.
        let ctx = Ctx::background().with_timeout(Duration::from_secs(30));
        let _defer = scopeguard::guard((), |_| ctx.cancel());
        let applier = ConfigApplier::new(self.app);
        let applied = if sub_sys.is_empty() {
            applier.apply_dynamic_config(&ctx, &*object_api, &server_config).await
        } else {
            applier.apply_dynamic_config_for_sub_sys(&ctx, &*object_api, &server_config, &sub_sys).await
        };
        grid::new_remote_err(applied.as_ref().err())
    }

// TraceHandler sends http trace messages back to peer rest client
    pub(crate) async fn trace_handler(&self, ctx: grid::Ctx, payload: Vec<u8>, out: mpsc::Sender<Vec<u8>>) -> Option<grid::RemoteErr> {
        let trace_opts: admin_types::ServiceTraceOpts = match serde_json::from_slice(&payload).map_err(anyhow::Error::from) {
            Ok(options) => options,
            Err(err) => {
                return grid::new_remote_err(Some(&err));
            }
        };
        let tracker = tokio_util::task::TaskTracker::new();

        // Trace Publisher uses nonblocking publish and hence does not wait for slow subscribers.
        // Use buffered channel to take care of burst sends or slow w.Write()
        let opts2 = trace_opts.clone();
        let err = self.app.tele.trace.subscribe_json(trace_opts.trace_types(), out, ctx.to_token().clone(), crate::internal::pubsub::SubscribeJSONOpts {
            filter: Some(Arc::new(move |entry: &admin_types::TraceInfo| -> bool { should_trace(entry, &opts2) })),
            tracker: Some(tracker.clone()),
            byte_buffer: Some(grid::get_byte_buffer),
        });
        if let Err(err) = err {
            return grid::new_remote_err(Some(&err));
        }

        // Publish bootstrap events that have already occurred before client could subscribe.
        if trace_opts.trace_types().includes(admin_types::TRACE_BOOTSTRAP) {
            let ctx2 = ctx.clone();
            let app = self.app;
            tokio::spawn(async move {
                app.tele.bootstrap_tracer.publish(&ctx2, &app.tele.trace);
            });
        }

        // Wait for remote to cancel and SubscribeJSON to exit.
        tracker.close();
        tracker.wait().await;
        None
    }

pub async fn background_heal_status_handler(&self, _: &mut grid::MSS) -> (grid::JSON<admin_types::BgHealState>, Option<grid::RemoteErr>) {
        let (state, ok) = get_local_background_heal_status(&self.app.heal, &Ctx::background(), self.app.infra.object_layer()).await;
        if !ok {
            return (ADMIN_TYPES_BG_HEAL_STATE.new_json(), grid::new_remote_err(Some(&anyhow::Error::new(PeerError::ServerNotInitialized))));
        }
        (ADMIN_TYPES_BG_HEAL_STATE.new_json_with(Box::new(state)), None)
    }

// ReloadSiteReplicationConfigHandler - reloads site replication configuration from the disks
    pub(crate) async fn reload_site_replication_config_handler(&self, _mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(object_api) = self.app.infra.object_layer() else {
            return (grid::NoPayload::default(), Self::not_initialized());
        };
        if let Some(system) = self.app.repl.site_replication_sys.clone() {
            peers_log_if(&Ctx::background(), system.initialize(&Ctx::background(), object_api.clone()).await.err().as_ref(), &[]);
        }
        (grid::NoPayload::default(), None)
    }

pub(crate) async fn reload_pool_meta_handler(&self, _mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(object_api) = self.app.infra.object_layer() else {
            return (grid::NoPayload::default(), Self::not_initialized());
        };
        let reloaded = pools_of(&object_api).reload_pool_meta(&Ctx::background()).await;
        (grid::NoPayload::default(), grid::new_remote_err(reloaded.as_ref().err()))
    }

pub(crate) async fn handler_clear_upload_id(&self, mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(object_api) = self.app.infra.object_layer() else {
            return (grid::NoPayload::default(), Self::not_initialized());
        };
        let pools = pools_of(&object_api);
        // No need to return errors, this is not a highly strict operation.
        let upload_id = mss.get_value(PEER_REST_UPLOAD_ID);
        if !upload_id.is_empty() {
            let _ = pools.clear_upload_id(&upload_id); // Go ignores the returned error
        }
        (grid::NoPayload::default(), None)
    }

pub(crate) async fn stop_rebalance_handler(&self, _mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        let Some(object_api) = self.app.infra.object_layer() else {
            return (grid::NoPayload::default(), Self::not_initialized());
        };
        let _ = pools_of(&object_api).stop_rebalance(); // Go ignores the returned error
        (grid::NoPayload::default(), None)
    }

pub(crate) async fn load_rebalance_meta_handler(&self, mss: &mut grid::MSS) -> (grid::NoPayload, Option<grid::RemoteErr>) {
        (grid::NoPayload::default(), self.load_rebalance_meta(mss).await)
    }

pub(super) async fn load_rebalance_meta(&self, mss: &grid::MSS) -> Option<grid::RemoteErr> {
        let Some(object_api) = self.app.infra.object_layer() else {
            return Self::not_initialized();
        };
        let start_rebalance = match crate::domain::kernel::parse::parse_bool(&mss.get_value(PEER_REST_START_REBALANCE)) {
            Ok(start_rebalance) => start_rebalance,
            Err(err) => return grid::new_remote_err(Some(&anyhow::Error::from(err))),
        };
        pools_of(&object_api).load_rebalance_meta(&Ctx::background()).await.expect("loading the rebalance record never fails: one that cannot be read is logged");
        if start_rebalance {
            Self::start_rebalance_in_background(object_api.clone());
        }
        None
    }

// TODO(port): go pools.StartRebalance() needs an owned/Arc handle to pools
    pub(super) fn start_rebalance_in_background(object_api: Arc<dyn ObjectLayer>) {
        tokio::spawn(async move {
            pools_of(&object_api).start_rebalance();
        });
    }
}
