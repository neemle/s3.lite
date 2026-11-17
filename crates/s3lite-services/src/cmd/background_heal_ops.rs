//! PORT OF go-src/cmd/background-heal-ops.go (189 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;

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

use std::time::Duration;

use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;

use crate::madmin;
use crate::pkg::env;

// healTask represents what to heal along with options
//
//	path: '/' =>  Heal disk formats along with metadata
//	path: 'bucket/' or '/bucket/' => Heal bucket
//	path: 'bucket/object' => Heal object
#[derive(Clone, Default, Debug)]
pub struct healTask {
    pub bucket: String,
    pub object: String,
    pub versionID: String,
    pub opts: madmin::HealOpts,
    // Healing response will be sent here
    pub respCh: Option<tokio::sync::mpsc::Sender<healResult>>,
}

// healResult represents a healing result with a possible error
pub struct healResult {
    pub result: madmin::HealResultItem,
    pub err: Option<Error>,
}

// healRoutine receives heal tasks, to heal buckets, objects and format.json
pub struct healRoutine {
    pub tasks: tokio::sync::mpsc::Sender<healTask>,
    // receiving half of `tasks` (a Go chan is both); shared by all workers
    pub tasksRx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<healTask>>>,
    pub workers: usize,
}

pub fn activeListeners() -> i64 {
    // Bucket notification and http trace are not costly, it is okay to ignore them
    // while counting the number of concurrent connections
    app().notify.http_listen.Subscribers() as i64 + app().tele.trace.Subscribers() as i64
}

pub async fn waitForLowIO(maxIO: i64, maxWait: Duration, currentIO: impl Fn() -> i64) {
    // No need to wait run at full speed.
    if maxIO <= 0 {
        return;
    }

    const waitTick: Duration = Duration::from_millis(100);

    let mut tmpMaxWait = maxWait;

    while currentIO() >= maxIO {
        if tmpMaxWait > Duration::ZERO {
            if tmpMaxWait < waitTick {
                tokio::time::sleep(tmpMaxWait).await;
                return;
            }
            tokio::time::sleep(waitTick).await;
            tmpMaxWait -= waitTick;
        }
        if tmpMaxWait <= Duration::ZERO {
            return;
        }
    }
}

pub fn currentHTTPIO() -> i64 {
    let httpServer = newHTTPServerFn();
    if httpServer.is_none() {
        return 0;
    }

    httpServer.unwrap().GetRequestCount() as i64 - activeListeners()
}

pub async fn waitForLowHTTPReq(heal: &HealState) {
    let (maxIO, maxWait, _) = heal.heal_config.read().Clone();
    waitForLowIO(maxIO, maxWait, currentHTTPIO).await;
}

pub async fn initBackgroundHealing(heal: &'static HealState, rt: &RuntimeState, ctx: &Ctx, objAPI: Arc<dyn ObjectLayer>) {
    let bgSeq = newBgHealSequence(heal);
    // Run the background healer
    for _ in 0..heal.background_heal_routine.workers {
        let (ctx, objAPI, bgSeq) = (ctx.clone(), objAPI.clone(), bgSeq.clone());
        spawn_supervised("background heal worker", ctx.to_token().clone(), move || {
            let (ctx, objAPI, bgSeq) = (ctx.clone(), objAPI.clone(), bgSeq.clone());
            async move { heal.background_heal_routine.AddWorker(&ctx, objAPI, Some(bgSeq)).await }
        });
    }

    heal.background_heal_state.LaunchNewHealSequence(rt, bgSeq, objAPI).await;
}

impl healRoutine {
    // Wait for heal requests and process them
    pub async fn AddWorker(&self, ctx: &Ctx, objAPI: Arc<dyn ObjectLayer>, bgSeq: Option<Arc<healSequence>>) {
        loop {
            let task = tokio::select! {
                task = async { self.tasksRx.lock().await.recv().await } => {
                    match task {
                        None => return,
                        Some(task) => task,
                    }
                }
                _ = ctx.cancelled() => {
                    return;
                }
            };

            let mut res = madmin::HealResultItem::default();
            let mut err: Option<Error> = None;
            if task.bucket == nopHeal {
                err = Some(StorageError::SkipFile.into());
            } else if task.bucket == SlashSeparator {
                match healDiskFormat(ctx, objAPI.clone(), task.opts.clone()).await {
                    Ok(r) => res = r,
                    Err(e) => err = Some(e),
                }
            } else {
                if task.object == "" {
                    match objAPI.HealBucket(ctx, &task.bucket, task.opts.clone()).await {
                        Ok(r) => res = r,
                        Err(e) => err = Some(e),
                    }
                } else {
                    // res, err = objAPI.HealObject(...): the result is kept when the heal failed
                    (res, err) = objAPI.HealObject(ctx, ObjectRef::new(&task.bucket, &task.object), &task.versionID, task.opts.clone()).await;
                }
            }

            if let Some(respCh) = task.respCh.as_ref() {
                let _ = respCh.send(healResult { result: res, err }).await;
                continue;
            }

            // when respCh is not set caller is not waiting but we
            // update the relevant metrics for them
            if let Some(bgSeq) = bgSeq.as_ref() {
                if err.is_none() {
                    bgSeq.countHealed(res.Type);
                } else {
                    bgSeq.countFailed(res.Type);
                }
            }
        }
    }
}

pub fn newHealRoutine() -> healRoutine {
    let mut workers: usize = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) / 2;

    let envHealWorkers = env::Get("_S3LITE_HEAL_WORKERS", "");
    if envHealWorkers != "" {
        match envHealWorkers.parse::<i64>() {
            Err(err) => {
                bugLogIf(&Ctx::default(), anyhow!("invalid _S3LITE_HEAL_WORKERS value: {}", err), &[]);
            }
            Ok(numHealers) => {
                workers = numHealers as usize;
            }
        }
    }

    if workers == 0 {
        workers = 4;
    }

    // unbuffered Go channel approximated by a capacity-1 mpsc channel
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    healRoutine {
        tasks: tx,
        tasksRx: Arc::new(tokio::sync::Mutex::new(rx)),
        workers,
    }
}

// healDiskFormat - heals format.json, return value indicates if a
// failure error occurred.
pub async fn healDiskFormat(ctx: &Ctx, objAPI: Arc<dyn ObjectLayer>, opts: madmin::HealOpts) -> Result<madmin::HealResultItem> {
    let res = objAPI.HealFormat(ctx, opts.DryRun).await;

    // return any error, ignore error returned when disks have
    // already healed.
    match res {
        Err(err) => {
            if err.to_string() != ErasureError::NoHealRequired.to_string() {
                return Err(err);
            }
            Ok(madmin::HealResultItem::default())
        }
        Ok(res) => Ok(res),
    }
}
