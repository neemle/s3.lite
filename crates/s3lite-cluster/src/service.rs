//! PORT OF go-src/cmd/service.go (113 lines)
#![warn(unused_must_use)]

use std::sync::Arc;
use anyhow::Result;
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

pub use ServiceSignal::*;




pub use s3lite_kernel::domain::kernel::global_context::{cancel_global_context, GLOBAL_CONTEXT};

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
