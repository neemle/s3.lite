//! PORT OF go-src/cmd/signals.go (125 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use s3lite_api::prelude::*;

use s3lite_api::internal::logger;
use s3lite_ctx::Ctx;

// systemd readiness protocol (Go: github.com/coreos/go-systemd/v22/daemon SdNotify). The messages are the same
// plain "READY=1" / "RELOADING=1" / "STOPPING=1" datagrams to $NOTIFY_SOCKET; without the variable it is a no-op.
pub mod sd_notify {
    pub enum NotifyState { Ready, Reloading, Stopping }

    #[cfg(target_os = "linux")]
    pub fn notify(unset_env: bool, state: &[NotifyState]) -> std::io::Result<()> {
        let st: Vec<::sd_notify::NotifyState> = state
            .iter()
            .map(|s| match s {
                NotifyState::Ready => ::sd_notify::NotifyState::Ready,
                NotifyState::Reloading => ::sd_notify::NotifyState::Reloading,
                NotifyState::Stopping => ::sd_notify::NotifyState::Stopping,
            })
            .collect();
        ::sd_notify::notify(unset_env, &st)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn notify(_unset_env: bool, _state: &[NotifyState]) -> std::io::Result<()> { Ok(()) }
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
    const shutdownTimeout: Duration = Duration::from_secs(60);

    let finished = tokio_util::sync::CancellationToken::new();
    {
        let finished = finished.clone();
        tokio::spawn(async move {
            app.heal.mrf_state.shutdown(&app.infra.drives).await;
            finished.cancel(); // close(finished)
        });
    }
    tokio::select! {
        _ = tokio::time::sleep(shutdownTimeout) => {}
        _ = finished.cancelled() => {}
    }
}

pub async fn handleSignals(app: App, handles: RootHandles) {
    // Custom exit function
    let exit = |success: bool| {
        if let Some(out) = handles.logger_output() {
            let _ = out.Close(); // Go ignores the returned error
        }

        // If global profiler is set stop before we exit.
        let _g = app.tele.profiler_mu.lock();
        for (_, p) in app.tele.profiler.lock().iter() {
            let _ = p.Stop(); // Go ignores the returned error
        }

        if success {
            std::process::exit(0);
        }

        std::process::exit(1);
    };

    let stopProcess = || async {
        shutdownHealMRFWithTimeout(app).await; // this can take time sometimes, it needs to be executed
        // before stopping s3 operations

        // send signal to various go-routines that they need to quit.
        cancelGlobalContext();

        if let Some(httpServer) = newHTTPServerFn() {
            if let Err(err) = httpServer.Shutdown() {
                if err.to_string() != "http: Server closed" {
                    shutdownLogIf(&Ctx::background(), Some(&err), &[]);
                }
            }
        }

        if let Some(objAPI) = newObjectLayerFn() {
            let r = objAPI.Shutdown(&Ctx::background()).await;
            shutdownLogIf(&Ctx::background(), r.as_ref().err(), &[]);
        }

        if app.cfg.browser_enabled.load(std::sync::atomic::Ordering::SeqCst) {
            if let Some(srv) = handles.console() {
                let r = srv.Shutdown();
                shutdownLogIf(&Ctx::background(), r.as_ref().err(), &[]);
            }
        }

        if let Some(n) = app.notify.event_notifier.read().clone() {
            n.RemoveAllBucketTargets();
        }

        true
    };

    loop {
        tokio::select! {
            err = async { app.life.http_server_error_ch.1.lock().await.recv().await } => {
                if let Some(err) = err {
                    shutdownLogIf(&Ctx::background(), Some(&err), &[]);
                }
                exit(stopProcess().await);
            }
            osSignal = async { app.life.os_signal_ch.1.lock().await.recv().await } => {
                if let Some(osSignal) = osSignal {
                    logger::Info("Exiting on signal: %s", &[&osSignal_String(osSignal).to_uppercase()]);
                }
                let _ = sd_notify::notify(false, &[sd_notify::NotifyState::Stopping]);
                exit(stopProcess().await);
            }
            signal = app.life.service_signal_ch.recv() => {
                match signal {
                    Some(serviceRestart) => {
                        logger::Info("Restarting on service signal", &[]);
                        let _ = sd_notify::notify(false, &[sd_notify::NotifyState::Reloading]);
                        let stop = stopProcess().await;
                        let rerr = restartProcess();
                        if rerr.is_ok() {
                            let _ = sd_notify::notify(false, &[sd_notify::NotifyState::Ready]);
                        }
                        shutdownLogIf(&Ctx::background(), rerr.as_ref().err(), &[]);
                        exit(stop && rerr.is_ok());
                    }
                    Some(serviceStop) => {
                        logger::Info("Stopping on service signal", &[]);
                        let _ = sd_notify::notify(false, &[sd_notify::NotifyState::Stopping]);
                        exit(stopProcess().await);
                    }
                    _ => {}
                }
            }
        }
    }
}

// os.Signal.String() for the signals delivered on globalOSSignalCh (i32 signal numbers).
fn osSignal_String(sig: i32) -> String {
    match sig {
        1 => "hangup".to_string(),
        2 => "interrupt".to_string(),
        3 => "quit".to_string(),
        15 => "terminated".to_string(),
        _ => format!("signal {}", sig),
    }
}
