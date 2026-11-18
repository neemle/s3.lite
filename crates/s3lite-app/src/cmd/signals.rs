//! PORT OF go-src/cmd/signals.go (125 lines)
#![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use s3lite_api::internal::logger;
use s3lite_ctx::Ctx;

// systemd readiness protocol (Go: github.com/coreos/go-systemd/v22/daemon SdNotify). The messages are the same
// plain "READY=1" / "RELOADING=1" / "STOPPING=1" datagrams to $NOTIFY_SOCKET; without the variable it is a no-op.
pub(crate) mod sd_notify {
    pub enum NotifyState { Ready, Reloading, Stopping }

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

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

pub(crate) async fn shutdown_heal_mrf_with_timeout(app: App) {
    const SHUTDOWN_TIMEOUT: Duration = Duration::from_mins(1);

    let finished = tokio_util::sync::CancellationToken::new();
    {
        let finished = finished.clone();
        tokio::spawn(async move {
            app.heal.mrf_state.shutdown(&app.infra.drives, &app.rt.sys_dirs()).await;
            finished.cancel(); // close(finished)
        });
    }
    tokio::select! {
        _ = tokio::time::sleep(SHUTDOWN_TIMEOUT) => {}
        _ = finished.cancelled() => {}
    }
}

// exitProcess closes the logger output and stops the profilers, then ends the process.
fn exit_process(app: App, handles: &RootHandles, success: bool) -> ! {
    if let Some(out) = handles.logger_output() {
        let _ = out.close(); // Go ignores the returned error
    }

    // If global profiler is set stop before we exit.
    let _g = app.tele.profiler_mu.lock();
    for (_, profiler) in app.tele.profiler.lock().iter() {
        let _ = profiler.stop(); // Go ignores the returned error
    }

    std::process::exit(if success { 0 } else { 1 });
}

// stopProcess shuts the server down; whether it did so cleanly.
async fn stop_process(app: App, _handles: &RootHandles) -> bool {
    shutdown_heal_mrf_with_timeout(app).await; // this can take time sometimes, it needs to be executed
    // before stopping s3 operations

    // send signal to various go-routines that they need to quit.
    cancel_global_context();

    if let Some(http_server) = new_http_server_of(app)
        && let Err(error) = http_server.shutdown()
            && error.to_string() != "http: Server closed" {
                shutdown_log_if(&Ctx::background(), Some(&error), &[]);
            }

    if let Some(obj_api) = app.infra.object_layer() {
        let shutdown_result = obj_api.shutdown(&Ctx::background()).await;
        shutdown_log_if(&Ctx::background(), shutdown_result.as_ref().err(), &[]);
    }

    if let Some(n) = app.notify.event_notifier.read().clone() {
        n.remove_all_bucket_targets();
    }

    true
}

pub(crate) async fn handle_signals(app: App, handles: RootHandles) {
    loop {
        tokio::select! {
            err = recv_http_server_error(app) => stop_on_http_server_error(app, &handles, err).await,
            os_signal = recv_os_signal(app) => stop_on_os_signal(app, &handles, os_signal).await,
            signal = app.life.service_signal_ch.recv() => handle_service_signal(app, &handles, signal).await,
        }
    }
}

// handleServiceSignal restarts or stops the process on the signals that ask for it.
async fn handle_service_signal(app: App, handles: &RootHandles, signal: Option<ServiceSignal>) {
    match signal {
        Some(ServiceRestart) => restart_on_service_signal(app, handles).await,
        Some(ServiceStop) => stop_on_service_signal(app, handles).await,
        _ => {}
    }
}

async fn recv_http_server_error(app: App) -> Option<Error> {
    app.life.http_server_error_ch.1.lock().await.recv().await
}

async fn recv_os_signal(app: App) -> Option<i32> {
    app.life.os_signal_ch.1.lock().await.recv().await
}

// stopOnHTTPServerError logs the error of the HTTP server, stops the server and ends the process.
async fn stop_on_http_server_error(app: App, handles: &RootHandles, err: Option<Error>) {
    if let Some(err) = err {
        shutdown_log_if(&Ctx::background(), Some(&err), &[]);
    }
    exit_process(app, handles, stop_process(app, handles).await);
}

// stopOnOSSignal stops the server and ends the process on a signal of the operating system.
async fn stop_on_os_signal(app: App, handles: &RootHandles, os_signal: Option<i32>) {
    if let Some(os_signal) = os_signal {
        logger::info("Exiting on signal: %s", &[&os_signal_string(os_signal).to_uppercase()]);
    }
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    exit_process(app, handles, stop_process(app, handles).await);
}

// restartOnServiceSignal stops the server and starts the process again.
async fn restart_on_service_signal(app: App, handles: &RootHandles) {
    logger::info("Restarting on service signal", &[]);
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Reloading]);
    let stop = stop_process(app, handles).await;
    let rerr = restart_process();
    if rerr.is_ok() {
        let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
    }
    shutdown_log_if(&Ctx::background(), rerr.as_ref().err(), &[]);
    exit_process(app, handles, stop && rerr.is_ok());
}

// stopOnServiceSignal stops the server and ends the process.
async fn stop_on_service_signal(app: App, handles: &RootHandles) {
    logger::info("Stopping on service signal", &[]);
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    exit_process(app, handles, stop_process(app, handles).await);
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

#[cfg(test)]
mod tests;
