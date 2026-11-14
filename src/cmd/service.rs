//! PORT OF go-src/cmd/service.go (113 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::Ordering;
use once_cell::sync::Lazy;
use crate::vendor::context::{self, Context, CancelFunc};
use crate::internal::ioutil as xioutil;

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

// Type of service signals currently supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(i64)]
pub enum serviceSignal {
    #[default]
    serviceRestart = 0, // Restarts the server.
    serviceStop,        // Stops the server.
    serviceReloadDynamic, // Reload dynamic config values.
    serviceFreeze,      // Freeze all S3 API calls.
    serviceUnFreeze,    // Un-Freeze previously frozen S3 API calls.
    // Add new service requests here.
}
pub use serviceSignal::*;

// Global service signal channel.
// (Go: make(chan serviceSignal) -- unbuffered; send/recv wrapper over a tokio mpsc channel)
pub struct serviceSignalCh {
    tx: tokio::sync::mpsc::Sender<serviceSignal>,
    rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<serviceSignal>>,
}

impl serviceSignalCh {
    pub async fn send(&self, s: serviceSignal) -> std::result::Result<(), tokio::sync::mpsc::error::SendError<serviceSignal>> {
        self.tx.send(s).await
    }

    pub async fn recv(&self) -> Option<serviceSignal> {
        self.rx.lock().await.recv().await
    }
}

pub static globalServiceSignalCh: Lazy<serviceSignalCh> = Lazy::new(|| {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    serviceSignalCh { tx, rx: tokio::sync::Mutex::new(rx) }
});

// GlobalContext context that is canceled when server is requested to shut down.
// cancelGlobalContext can be used to indicate server shutdown.
static _globalContextPair: Lazy<(Context, CancelFunc)> = Lazy::new(|| context::WithCancel(&context::Background()));
pub static GlobalContext: Lazy<Context> = Lazy::new(|| _globalContextPair.0.clone());

pub fn cancelGlobalContext() {
    (_globalContextPair.1)()
}

// restartProcess starts a new process passing it the active fd's. It
// doesn't fork, but starts a new process using the same environment and
// arguments as when it was originally started. This allows for a newly
// deployed binary to be started. It returns the pid of the newly started
// process when successful.
pub fn restartProcess() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if std::env::consts::OS == globalWindowsOSName {
        let mut cmd = std::process::Command::new(&args[0]);
        cmd.args(&args[1..]);
        cmd.stdout(std::process::Stdio::inherit());
        cmd.stderr(std::process::Stdio::inherit());
        cmd.stdin(std::process::Stdio::inherit());
        cmd.envs(std::env::vars());
        let err = cmd.status();
        if let Ok(st) = &err {
            std::process::exit(0);
        }
        return err.map(|_| ()).map_err(|e| e.into());
    }

    // Use the original binary location. This works with symlinks such that if
    // the file it points to has been changed we will use the updated symlink.
    let argv0 = which::which(&args[0])?;

    // Invokes the execve system call.
    // Re-uses the same pid. This preserves the pid over multiple server-respawns.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(&argv0);
        cmd.arg0(&args[0]);
        cmd.args(&args[1..]);
        let err = cmd.exec();
        return Err(err.into());
    }
    #[cfg(not(unix))]
    {
        unreachable!()
    }
}

// freezeServices will freeze all incoming S3 API calls.
// For each call, unfreezeServices must be called once.
pub fn freezeServices() {
    // Use atomics for globalServiceFreeze, so we can read without locking.
    // We need a lock since we are need the 2 atomic values to remain in sync.
    let _g = globalServiceFreezeMu.lock();
    // If multiple calls, first one creates channel.
    let cnt = globalServiceFreezeCnt.fetch_add(1, Ordering::SeqCst) + 1;
    if cnt == 1 {
        // make(chan struct{}) -- closed (cancelled) when unfrozen
        let ch: Arc<dyn std::any::Any + Send + Sync> = Arc::new(tokio_util::sync::CancellationToken::new());
        *globalServiceFreeze.write() = Some(ch);
    }
}

// unfreezeServices will unfreeze all incoming S3 API calls.
// For each call, unfreezeServices must be called once.
pub fn unfreezeServices() {
    // We need a lock since we need the 2 atomic values to remain in sync.
    let _g = globalServiceFreezeMu.lock();
    // Close when we reach 0
    let cnt = globalServiceFreezeCnt.fetch_sub(1, Ordering::SeqCst) - 1;
    if cnt <= 0 {
        // Set to a nil channel.
        let val = globalServiceFreeze.write().take();
        if let Some(val) = val {
            if let Some(ch) = val.downcast_ref::<tokio_util::sync::CancellationToken>() {
                // Close previous non-nil channel.
                ch.cancel(); // xioutil.SafeClose(ch)
            }
        }
        globalServiceFreezeCnt.store(0, Ordering::SeqCst); // Don't risk going negative.
    }
}
