//! PORT OF go-src/cmd/shared-lock.go (87 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;

use tokio::sync::mpsc;
use s3lite_ctx::Ctx;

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


pub struct SharedLock {
    // chan LockContext (Go unbuffered channel): sender half + receiver half
    pub lock_context: mpsc::Sender<LockContext>,
    pub lock_context_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<LockContext>>>,
    // how long a try to take the leader lock may wait
    pub timeout: Arc<DynamicTimeout>,
}

impl SharedLock {
    pub(crate) async fn background_routine(&self, ctx: Ctx, obj_api: Arc<dyn ObjectLayer>, lock_name: String) {
        loop {
            // Once the context is done the lock cannot be taken again: do not ask for it without end.
            if ctx.is_cancelled() {
                return;
            }
            let locker = obj_api.new_ns_lock(obj_api.sys_dirs().meta(), &[lock_name.as_str()]);
            let Ok(lkctx) = locker.get_lock(&ctx, &self.timeout).await else { continue };

            // keepLock:
            loop {
                tokio::select! {
                    _ = ctx.cancelled() => {
                        return;
                    }
                    _ = lkctx.context().cancelled() => {
                        // The context of the lock is canceled, this can happen
                        // if one lock lost quorum due to cluster instability
                        // in that case, try to lock again.
                        break; // break keepLock
                    }
                    _ = self.lock_context.send(lkctx.clone()) => {
                        // Send the lock context to anyone asking for it
                    }
                }
            }
        }
    }
}

pub(crate) fn merge_context(ctx1: &Ctx, ctx2: &Ctx) -> Ctx {
    let ctx = Ctx::background().child();
    let cancel = ctx.clone();
    {
        let ctx1 = ctx1.clone();
        let ctx2 = ctx2.clone();
        let ctx = ctx.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = ctx1.cancelled() => {}
                _ = ctx2.cancelled() => {}
                // The lock acquirer decides to cancel, exit this goroutine
                _ = ctx.cancelled() => {}
            }

            cancel.cancel();
        });
    }
    ctx
}

impl SharedLock {
    pub async fn get_lock(&self, ctx: &Ctx) -> Ctx {
        let l = self.lock_context_rx.lock().await.recv().await.unwrap();
        merge_context(&l.context(), ctx)
    }
}

pub(crate) fn new_shared_lock(ctx: Ctx, obj_api: Arc<dyn ObjectLayer>, lock_name: String, timeout: Arc<DynamicTimeout>) -> Arc<SharedLock> {
    let (sender, receiver) = mpsc::channel::<LockContext>(1);
    let l = Arc::new(SharedLock {
        lock_context: sender,
        lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        timeout,
    });
    {
        let l = l.clone();
        spawn_supervised("shared lock", ctx.to_token(), move || {
            let (l, ctx, obj_api, lock_name) = (l.clone(), ctx.clone(), obj_api.clone(), lock_name.clone());
            async move { l.background_routine(ctx, obj_api, lock_name).await }
        });
    }

    l
}
