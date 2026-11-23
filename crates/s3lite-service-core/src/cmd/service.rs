//! PORT OF go-src/cmd/service.go (113 lines)
#![warn(unused_must_use)]
use anyhow::Result;
use crate::cmd::cmd;
use crate::cmd::hub_ports::ServiceControlBroadcast;
use crate::cmd::service::ServiceSignal::{
    ServiceFreeze, ServiceReloadDynamic, ServiceRestart, ServiceStop, ServiceUnFreeze,
};
use s3lite_xl_storage::cmd::rename;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use std::sync::atomic::Ordering;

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
#[serde(rename = "serviceSignal")]
pub enum ServiceSignal {
    #[serde(rename = "serviceRestart")]
    #[default]
    ServiceRestart = 0, // Restarts the server.
    #[serde(rename = "serviceStop")]
    ServiceStop,        // Stops the server.
    #[serde(rename = "serviceReloadDynamic")]
    ServiceReloadDynamic, // Reload dynamic config values.
    #[serde(rename = "serviceFreeze")]
    ServiceFreeze,      // Freeze all S3 API calls.
    #[serde(rename = "serviceUnFreeze")]
    ServiceUnFreeze,    // Un-Freeze previously frozen S3 API calls.
    // Add new service requests here.
}
pub use ServiceSignal::*;

// Global service signal channel.
// (Go: make(chan serviceSignal) -- unbuffered; send/recv wrapper over a tokio mpsc channel)
pub struct ServiceSignalCh {
    pub tx: tokio::sync::mpsc::Sender<ServiceSignal>,
    pub rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<ServiceSignal>>,
}

impl ServiceSignalCh {
    pub async fn send(&self, s: ServiceSignal) -> std::result::Result<(), tokio::sync::mpsc::error::SendError<ServiceSignal>> {
        self.tx.send(s).await
    }

    pub async fn recv(&self) -> Option<ServiceSignal> {
        self.rx.lock().await.recv().await
    }
}


pub use crate::domain::kernel::global_context::{cancel_global_context, GLOBAL_CONTEXT};

// restartProcess starts a new process passing it the active fd's. It
// doesn't fork, but starts a new process using the same environment and
// arguments as when it was originally started. This allows for a newly
// deployed binary to be started. It returns the pid of the newly started
// process when successful.
pub fn restart_process() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // Use the original binary location. This works with symlinks such that if
    // the file it points to has been changed we will use the updated symlink.
    let argv0 = which::which(&args[0])?;

    // Invokes the execve system call.
    // Re-uses the same pid. This preserves the pid over multiple server-respawns.
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(&argv0);
    cmd.arg0(&args[0]);
    cmd.args(&args[1..]);
    Err(cmd.exec().into())
}

impl LifeState {
    // freezeServices will freeze all incoming S3 API calls.
    // For each call, unfreezeServices must be called once.
    pub fn freeze_services(&self) {
        // Use atomics for globalServiceFreeze, so we can read without locking.
        // We need a lock since we are need the 2 atomic values to remain in sync.
        let _g = self.service_freeze_mu.lock();
        // If multiple calls, first one creates channel.
        let count = self.service_freeze_cnt.fetch_add(1, Ordering::SeqCst) + 1;
        if count == 1 {
            // make(chan struct{}) -- closed (cancelled) when unfrozen
            let ch: Arc<dyn std::any::Any + Send + Sync> = Arc::new(tokio_util::sync::CancellationToken::new());
            *self.service_freeze.write() = Some(ch);
        }
    }

    // unfreezeServices will unfreeze all incoming S3 API calls.
    // For each call, unfreezeServices must be called once.
    pub fn unfreeze_services(&self) {
        // We need a lock since we need the 2 atomic values to remain in sync.
        let _g = self.service_freeze_mu.lock();
        // Close when we reach 0
        let count = self.service_freeze_cnt.fetch_sub(1, Ordering::SeqCst) - 1;
        if count <= 0 {
            // Set to a nil channel.
            let value = self.service_freeze.write().take();
            if let Some(ch) = value.as_ref().and_then(|v| v.downcast_ref::<tokio_util::sync::CancellationToken>()) {
                // Close previous non-nil channel.
                ch.cancel(); // xioutil.SafeClose(ch)
            }
            self.service_freeze_cnt.store(0, Ordering::SeqCst); // Don't risk going negative.
        }
    }
}
