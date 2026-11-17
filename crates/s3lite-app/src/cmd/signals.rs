//! PORT OF go-src/cmd/signals.go (125 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use s3lite_api::internal::logger;
use s3lite_ctx::Ctx;

// systemd readiness protocol (Go: github.com/coreos/go-systemd/v22/daemon SdNotify). The messages are the same
// plain "READY=1" / "RELOADING=1" / "STOPPING=1" datagrams to $NOTIFY_SOCKET; without the variable it is a no-op.
pub mod sd_notify {
    pub enum NotifyState { Ready, Reloading, Stopping }

    pub fn notify(state: &[NotifyState]) -> std::io::Result<()> {
        let st: Vec<::sd_notify::NotifyState> = state
            .iter()
            .map(|s| match s {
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

pub async fn shutdownHealMRFWithTimeout(app: App) {
    const shutdownTimeout: Duration = Duration::from_mins(1);

    let finished = tokio_util::sync::CancellationToken::new();
    {
        let finished = finished.clone();
        tokio::spawn(async move {
            app.heal.mrf_state.shutdown(&app.infra.drives, &app.rt.sys_dirs()).await;
            finished.cancel(); // close(finished)
        });
    }
    tokio::select! {
        _ = tokio::time::sleep(shutdownTimeout) => {}
        _ = finished.cancelled() => {}
    }
}

// exitProcess closes the logger output and stops the profilers, then ends the process.
fn exitProcess(app: App, handles: &RootHandles, success: bool) -> ! {
    if let Some(out) = handles.logger_output() {
        let _ = out.Close(); // Go ignores the returned error
    }

    // If global profiler is set stop before we exit.
    let _g = app.tele.profiler_mu.lock();
    for (_, p) in app.tele.profiler.lock().iter() {
        let _ = p.Stop(); // Go ignores the returned error
    }

    std::process::exit(if success { 0 } else { 1 });
}

// stopProcess shuts the server down; whether it did so cleanly.
async fn stopProcess(app: App, handles: &RootHandles) -> bool {
    shutdownHealMRFWithTimeout(app).await; // this can take time sometimes, it needs to be executed
    // before stopping s3 operations

    // send signal to various go-routines that they need to quit.
    cancelGlobalContext();

    if let Some(httpServer) = newHTTPServerOf(app)
        && let Err(err) = httpServer.Shutdown()
            && err.to_string() != "http: Server closed" {
                shutdownLogIf(&Ctx::background(), Some(&err), &[]);
            }

    if let Some(objAPI) = app.infra.object_layer() {
        let r = objAPI.Shutdown(&Ctx::background()).await;
        shutdownLogIf(&Ctx::background(), r.as_ref().err(), &[]);
    }

    if app.cfg.browser_enabled.load(std::sync::atomic::Ordering::SeqCst)
        && let Some(srv) = handles.console() {
            let r = srv.Shutdown();
            shutdownLogIf(&Ctx::background(), r.as_ref().err(), &[]);
        }

    if let Some(n) = app.notify.event_notifier.read().clone() {
        n.RemoveAllBucketTargets();
    }

    true
}

pub async fn handleSignals(app: App, handles: RootHandles) {
    loop {
        tokio::select! {
            err = recvHTTPServerError(app) => stopOnHTTPServerError(app, &handles, err).await,
            osSignal = recvOSSignal(app) => stopOnOSSignal(app, &handles, osSignal).await,
            signal = app.life.service_signal_ch.recv() => handleServiceSignal(app, &handles, signal).await,
        }
    }
}

// handleServiceSignal restarts or stops the process on the signals that ask for it.
async fn handleServiceSignal(app: App, handles: &RootHandles, signal: Option<serviceSignal>) {
    match signal {
        Some(serviceRestart) => restartOnServiceSignal(app, handles).await,
        Some(serviceStop) => stopOnServiceSignal(app, handles).await,
        _ => {}
    }
}

async fn recvHTTPServerError(app: App) -> Option<Error> {
    app.life.http_server_error_ch.1.lock().await.recv().await
}

async fn recvOSSignal(app: App) -> Option<i32> {
    app.life.os_signal_ch.1.lock().await.recv().await
}

// stopOnHTTPServerError logs the error of the HTTP server, stops the server and ends the process.
async fn stopOnHTTPServerError(app: App, handles: &RootHandles, err: Option<Error>) {
    if let Some(err) = err {
        shutdownLogIf(&Ctx::background(), Some(&err), &[]);
    }
    exitProcess(app, handles, stopProcess(app, handles).await);
}

// stopOnOSSignal stops the server and ends the process on a signal of the operating system.
async fn stopOnOSSignal(app: App, handles: &RootHandles, osSignal: Option<i32>) {
    if let Some(osSignal) = osSignal {
        logger::Info("Exiting on signal: %s", &[&osSignal_String(osSignal).to_uppercase()]);
    }
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    exitProcess(app, handles, stopProcess(app, handles).await);
}

// restartOnServiceSignal stops the server and starts the process again.
async fn restartOnServiceSignal(app: App, handles: &RootHandles) {
    logger::Info("Restarting on service signal", &[]);
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Reloading]);
    let stop = stopProcess(app, handles).await;
    let rerr = restartProcess();
    if rerr.is_ok() {
        let _ = sd_notify::notify(&[sd_notify::NotifyState::Ready]);
    }
    shutdownLogIf(&Ctx::background(), rerr.as_ref().err(), &[]);
    exitProcess(app, handles, stop && rerr.is_ok());
}

// stopOnServiceSignal stops the server and ends the process.
async fn stopOnServiceSignal(app: App, handles: &RootHandles) {
    logger::Info("Stopping on service signal", &[]);
    let _ = sd_notify::notify(&[sd_notify::NotifyState::Stopping]);
    exitProcess(app, handles, stopProcess(app, handles).await);
}

// os.Signal.String() for the signals delivered on globalOSSignalCh (i32 signal numbers).
fn osSignal_String(sig: i32) -> String {
    match sig {
        1 => "hangup".to_string(),
        2 => "interrupt".to_string(),
        3 => "quit".to_string(),
        15 => "terminated".to_string(),
        _ => format!("signal {sig}"),
    }
}
