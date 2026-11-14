//! PORT OF go-src/cmd/shared-lock.go (87 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::util::supervisor::spawn_supervised;

use tokio::sync::mpsc;
use once_cell::sync::Lazy;
use crate::vendor::context::{self, Context, CancelFunc};

// Copyright (c) 2015-2022 MinIO, Inc.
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

pub static sharedLockTimeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeoutWithOpts(dynamicTimeoutOpts {
    timeout: Duration::from_secs(30),
    minimum: Duration::from_secs(10),
    retryInterval: Duration::from_secs(60),
}));

pub struct sharedLock {
    // chan LockContext (Go unbuffered channel): sender half + receiver half
    pub lockContext: mpsc::Sender<LockContext>,
    pub lockContextRx: Arc<tokio::sync::Mutex<mpsc::Receiver<LockContext>>>,
}

impl sharedLock {
    pub async fn backgroundRoutine(&self, ctx: Context, objAPI: Arc<dyn ObjectLayer>, lockName: String) {
        loop {
            let locker = objAPI.NewNSLock(sysMetaBucket, &[lockName.as_str()]);
            let lkctx = match locker.GetLock(&ctx, &sharedLockTimeout).await {
                Ok(v) => v,
                Err(_) => continue,
            };

            // keepLock:
            loop {
                tokio::select! {
                    _ = ctx.Done() => {
                        return;
                    }
                    _ = lkctx.Context().Done() => {
                        // The context of the lock is canceled, this can happen
                        // if one lock lost quorum due to cluster instability
                        // in that case, try to lock again.
                        break; // break keepLock
                    }
                    _ = self.lockContext.send(lkctx.clone()) => {
                        // Send the lock context to anyone asking for it
                    }
                }
            }
        }
    }
}

pub fn mergeContext(ctx1: &Context, ctx2: &Context) -> (Context, CancelFunc) {
    let (ctx, cancel) = context::WithCancel(&context::Background());
    {
        let ctx1 = ctx1.clone();
        let ctx2 = ctx2.clone();
        let ctx = ctx.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = ctx1.Done() => {}
                _ = ctx2.Done() => {}
                // The lock acquirer decides to cancel, exit this goroutine
                _ = ctx.Done() => {}
            }

            cancel();
        });
    }
    (ctx, cancel)
}

impl sharedLock {
    pub async fn GetLock(&self, ctx: &Context) -> (Context, CancelFunc) {
        let l = self.lockContextRx.lock().await.recv().await.unwrap();
        mergeContext(&l.Context(), ctx)
    }
}

pub fn newSharedLock(ctx: Context, objAPI: Arc<dyn ObjectLayer>, lockName: String) -> Arc<sharedLock> {
    let (tx, rx) = mpsc::channel::<LockContext>(1);
    let l = Arc::new(sharedLock {
        lockContext: tx,
        lockContextRx: Arc::new(tokio::sync::Mutex::new(rx)),
    });
    {
        let l = l.clone();
        spawn_supervised("shared lock", ctx.token.clone(), move || {
            let (l, ctx, objAPI, lockName) = (l.clone(), ctx.clone(), objAPI.clone(), lockName.clone());
            async move { l.backgroundRoutine(ctx, objAPI, lockName).await }
        });
    }

    l
}
