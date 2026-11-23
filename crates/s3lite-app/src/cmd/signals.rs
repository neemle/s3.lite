//! PORT OF go-src/cmd/signals.go (125 lines)
//!
//! The end of a server run. `handle_signals` waits for the first thing that ends it (an operating system signal, an error of
//! the HTTP server, a service signal of the admin API), lets the [`StopEffects`] stop the server and returns the exit status
//! of the process; nothing here ends the process itself.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::{App, signals};
use crate::cmd::process_handles::RootHandles;
use crate::cmd::server_main::IoWriteCloser;
use s3lite_erasure::cmd::ReadAt;
use s3lite_erasure::env::EngineHost;
use s3lite_kernel::domain::kernel::global_context::{GLOBAL_CONTEXT, cancel_global_context};
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    BucketMetadataStore, DataUsageCacheIO, HealSlots, NotificationRules, PoolDecommissionControl,
    RemoteTargetAdministration, ServiceSignal, SrDepsPorts, cfg, new_event_notifier,
    new_http_server_of, restart_process, set_http_server, shutdown_log_if,
};
use s3lite_types::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::sse::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_services::cmd::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use std::io::Write as _;

use s3lite_api::internal::logger;
use s3lite_ctx::Ctx;
use std::future::Future;

// systemd readiness protocol (Go: github.com/coreos/go-systemd/v22/daemon SdNotify). The messages are the same
// plain "READY=1" / "RELOADING=1" / "STOPPING=1" datagrams to $NOTIFY_SOCKET; without the variable it is a no-op.
pub(crate) mod sd_notify {
    pub(crate) enum NotifyState { Ready, Reloading, Stopping }

    pub fn notify(state: &[NotifyState]) -> std::io::Result<()> {
        let st: Vec<::sd_notify::NotifyState> = state
            .iter()
            .map(|name| match name {
                NotifyState::Ready => ::sd_notify::NotifyState::Ready,
                NotifyState::Reloading => ::sd_notify::NotifyState::Reloading,
                NotifyState::Stopping => ::sd_notify::NotifyState::Stopping,
            })
            .collect();
        ::sd_notify::notify(&st)
    }
}

/// How long the stop waits for the heal queue to be written out before it goes on.
const HEAL_SHUTDOWN_TIMEOUT: Duration = Duration::from_mins(1);

/// What ends a run of the server. A closed channel (which the state never closes) reads as an event without a payload.
#[derive(Debug)]
pub(crate) enum StopReason {
    /// The listener of the HTTP server failed.
    HttpServerError(Option<Error>),
    /// The process got a signal of the operating system (its number).
    OsSignal(Option<i32>),
    /// The admin API asked for a restart.
    ServiceRestart,
    /// The admin API asked to stop.
    ServiceStop,
}

impl StopReason {
    /// The reason a service signal is, when it is one that ends the run (the other service signals are handled where they
    /// are sent to).
    fn of_service_signal(signal: Option<ServiceSignal>) -> Option<StopReason> {
        match signal {
            Some(ServiceRestart) => Some(StopReason::ServiceRestart),
            Some(ServiceStop) => Some(StopReason::ServiceStop),
            _ => None,
        }
    }

    /// The exit status of a stop that went well: a hangup ends the process the way the default action of the signal does (129).
    fn clean_status(&self) -> i32 {
        match self {
            StopReason::OsSignal(Some(1)) => 129,
            _ => 0,
        }
    }
}

/// What stopping the server does to the process, apart from deciding why and with which status.
pub(crate) trait StopEffects {
    /// Writes out the heal queue, cancels the background work and shuts the listener and the object layer down.
    fn stop_server(&self) -> impl Future<Output = ()>;
    /// Closes the log output: the last thing before the process ends.
    fn release_outputs(&self);
    /// Starts the process again (it returns only when that failed).
    fn restart_process(&self) -> Result<()>;
}

/// The effects on the state of the running process.
pub(crate) struct ProcessStop {
    app: App,
    handles: RootHandles,
    /// Tells the background work of the process to end.
    cancel_background: fn(),
}

impl ProcessStop {
    pub(crate) fn new(app: App, handles: RootHandles) -> ProcessStop {
        ProcessStop { app, handles, cancel_background: cancel_global_context }
    }
}

impl StopEffects for ProcessStop {
    async fn stop_server(&self) {
        let app = self.app;
        // this can take time sometimes, it needs to be executed before stopping s3 operations
        completes_within(HEAL_SHUTDOWN_TIMEOUT, app.heal.mrf_state().shutdown(&app.infra.drives, &app.cells.rt.sys_dirs())).await;

        // send signal to various go-routines that they need to quit.
        (self.cancel_background)();

        // a listener that was never started or is closed already has nothing to shut down
        if let Some(http_server) = new_http_server_of(&app.infra, &app.life) {
            let _ = http_server.shutdown();
        }

        if let Some(obj_api) = app.infra.object_layer() {
            let shutdown_result = obj_api.shutdown(&Ctx::background()).await;
            shutdown_log_if(&Ctx::background(), shutdown_result.as_ref().err(), &[]);
        }

        if let Some(notifier) = app.notify.event_notifier.read().clone() {
            notifier.remove_all_bucket_targets();
        }
    }

    fn release_outputs(&self) {
        if let Some(output) = self.handles.logger_output() {
            let _ = output.close(); // Go ignores the returned error
        }
    }

    fn restart_process(&self) -> Result<()> {
        self.handles.restart()
    }
}

/// Waits for `work`, but no longer than `limit`; whether it finished.
async fn completes_within(limit: Duration, work: impl Future<Output = ()>) -> bool {
    tokio::time::timeout(limit, work).await.is_ok()
}

/// Waits for the event that ends the run, stops the server and returns the exit status of the process.
pub(crate) async fn handle_signals(app: App, effects: &impl StopEffects) -> i32 {
    let reason = next_stop_reason(app).await;
    let status = stop_for(effects, &reason).await;
    effects.release_outputs();
    status
}

/// The first event that ends the run; a service signal that does not end it is passed over.
async fn next_stop_reason(app: App) -> StopReason {
    loop {
        tokio::select! {
            error = recv_http_server_error(app) => return StopReason::HttpServerError(error),
            signal = recv_os_signal(app) => return StopReason::OsSignal(signal),
            signal = app.life.service_signal_ch.recv() => {
                if let Some(reason) = StopReason::of_service_signal(signal) {
                    return reason;
                }
            }
        }
    }
}

async fn recv_http_server_error(app: App) -> Option<Error> {
    app.life.http_server_error_ch.1.lock().await.recv().await
}

async fn recv_os_signal(app: App) -> Option<i32> {
    app.life.os_signal_ch.1.lock().await.recv().await
}

/// Tells systemd and the log what happens, stops the server and returns the exit status.
async fn stop_for(effects: &impl StopEffects, reason: &StopReason) -> i32 {
    match reason {
        StopReason::HttpServerError(error) => shutdown_log_if(&Ctx::background(), error.as_ref(), &[]),
        StopReason::OsSignal(signal) => {
            let name = signal.map_or_else(String::new, |number| os_signal_string(number).to_uppercase());
            logger::info("Exiting on signal: %s", &[&name]);
            let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
        }
        StopReason::ServiceStop => {
            logger::info("Stopping on service signal", &[]);
            let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
        }
        StopReason::ServiceRestart => return restart(effects).await,
    }
    effects.stop_server().await;
    reason.clean_status()
}

/// Stops the server and starts the process again: the status is 1 when the process did not start.
async fn restart(effects: &impl StopEffects) -> i32 {
    logger::info("Restarting on service signal", &[]);
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Reloading]);
    effects.stop_server().await;
    let restarted = effects.restart_process();
    if restarted.is_ok() {
        let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
    }
    shutdown_log_if(&Ctx::background(), restarted.as_ref().err(), &[]);
    i32::from(restarted.is_err())
}

// os.Signal.String() for the signals delivered on globalOSSignalCh (i32 signal numbers).
fn os_signal_string(signal: i32) -> String {
    match signal {
        1 => "hangup".to_string(),
        2 => "interrupt".to_string(),
        3 => "quit".to_string(),
        15 => "terminated".to_string(),
        _ => format!("signal {signal}"),
    }
}

/// The signals of the operating system the process turns into a stop: interrupt, terminate and quit always, hangup where the
/// process is the init process of a container.
pub(crate) struct OsSignalListener {
    app: App,
    /// As PID 1 of a container the kernel drops signals that have no handler, so there SIGHUP must be handled to end the process
    /// like the default action does; elsewhere the default action (or a `nohup` SIG_IGN) stays untouched.
    handles_hangup: bool,
    /// Whether the certificate manager takes the hangup to reload the certificates.
    hangup_reloads_certs: fn() -> bool,
}

impl OsSignalListener {
    pub(crate) fn new(app: App, process_id: u32, hangup_reloads_certs: fn() -> bool) -> OsSignalListener {
        OsSignalListener { app, handles_hangup: process_id == 1, hangup_reloads_certs }
    }

    /// Forwards each signal to the channel of the signal handler, forever.
    pub(crate) async fn listen(self) -> std::io::Result<()> {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigint = signal(SignalKind::interrupt())?;
        let mut sigterm = signal(SignalKind::terminate())?;
        let mut sigquit = signal(SignalKind::quit())?;
        if self.handles_hangup {
            tokio::spawn(Self::forward_hangup(self.app, self.hangup_reloads_certs, signal(SignalKind::hangup())?));
        }
        loop {
            let signal_number = tokio::select! {
                _ = sigint.recv() => 2,
                _ = sigterm.recv() => 15,
                _ = sigquit.recv() => 3,
            };
            let _ = self.app.life.os_signal_ch.0.try_send(signal_number);
        }
    }

    /// With TLS certificates loaded, certs.Manager.ReloadOnSignal(SIGHUP) takes the signal: reload, no stop.
    async fn forward_hangup(app: App, reloads_certs: fn() -> bool, mut hangup: tokio::signal::unix::Signal) {
        while hangup.recv().await.is_some() {
            if !reloads_certs() {
                let _ = app.life.os_signal_ch.0.try_send(1);
            }
        }
    }
}

#[cfg(test)]
mod tests;
