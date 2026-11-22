//! PORT OF go-src/cmd/background-heal-ops.go (189 lines)
#![warn(unused_must_use)]
use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_types::domain::types::ErasureError;
use anyhow::Error;
use crate::HealSequence;
use crate::NOP_HEAL;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use s3lite_service_core::cmd::bug_log_if;
use crate::new_bg_heal_sequence;
use s3lite_api_vocabulary::new_http_server_of;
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

use s3lite_ctx::Ctx;

use s3lite_admin_types as admin_types;
use s3lite_kernel::pkg::env;

// healTask represents what to heal along with options
//
//	path: '/' =>  Heal disk formats along with metadata
//	path: 'bucket/' or '/bucket/' => Heal bucket
//	path: 'bucket/object' => Heal object
#[derive(Clone, Default, Debug)]
pub struct HealTask {
    pub bucket: String,
    pub object: String,
    pub version_id: String,
    pub opts: admin_types::HealOpts,
    // Healing response will be sent here
    pub resp_ch: Option<tokio::sync::mpsc::Sender<HealResult>>,
}

// healResult represents a healing result with a possible error
pub struct HealResult {
    pub result: admin_types::HealResultItem,
    pub err: Option<Error>,
}

// healRoutine receives heal tasks, to heal buckets, objects and format.json
pub struct HealRoutine {
    pub tasks: tokio::sync::mpsc::Sender<HealTask>,
    // receiving half of `tasks` (a Go chan is both); shared by all workers
    pub tasks_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<HealTask>>>,
    pub workers: usize,
}

pub fn active_listeners(app: &AppState) -> i64 {
    // http trace is not costly, it is okay to ignore them
    // while counting the number of concurrent connections
    app.tele.trace.subscribers() as i64
}

pub async fn wait_for_low_io(max_io: i64, max_wait: Duration, current_io: impl Fn() -> i64) {
    // No need to wait run at full speed.
    if max_io <= 0 {
        return;
    }

    const WAIT_TICK: Duration = Duration::from_millis(100);

    let mut tmp_max_wait = max_wait;

    while current_io() >= max_io {
        if tmp_max_wait > Duration::ZERO {
            if tmp_max_wait < WAIT_TICK {
                tokio::time::sleep(tmp_max_wait).await;
                return;
            }
            tokio::time::sleep(WAIT_TICK).await;
            tmp_max_wait -= WAIT_TICK;
        }
        if tmp_max_wait <= Duration::ZERO {
            return;
        }
    }
}

pub fn current_httpio(app: &AppState) -> i64 {
    new_http_server_of(app).map_or(0, |http_server| http_server.get_request_count() as i64 - active_listeners(app))
}

pub async fn wait_for_low_http_req(app: &AppState) {
    let (max_io, max_wait, _) = app.heal.heal_config.read().duplicate();
    wait_for_low_io(max_io, max_wait, || current_httpio(app)).await;
}

pub async fn init_background_healing(app: &'static AppState, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let (heal, runtime) = (&app.heal, &app.rt);
    let bg_seq = new_bg_heal_sequence(app);
    // Run the background healer
    for _ in 0..heal.background_heal_routine.workers {
        let (ctx, obj_api, bg_seq) = (ctx.clone(), obj_api.clone(), bg_seq.clone());
        spawn_supervised("background heal worker", ctx.to_token(), move || {
            let (ctx, obj_api, bg_seq) = (ctx.clone(), obj_api.clone(), bg_seq.clone());
            async move { heal.background_heal_routine.add_worker(&ctx, obj_api, Some(bg_seq)).await }
        });
    }

    heal.background_heal_state.launch_new_heal_sequence(runtime, bg_seq, obj_api).await;
}

impl HealRoutine {
    // Heals what the task names: the disk format, a bucket or an object. The result is kept when the heal failed.
    async fn run_heal_task(ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, task: &HealTask) -> (admin_types::HealResultItem, Option<Error>) {
        if task.bucket == NOP_HEAL {
            return (admin_types::HealResultItem::default(), Some(StorageError::SkipFile.into()));
        }
        let healed = if task.bucket == SLASH_SEPARATOR {
            heal_disk_format(ctx, obj_api.clone(), task.opts.clone()).await
        } else if task.object.is_empty() {
            obj_api.heal_bucket(ctx, &task.bucket, task.opts.clone()).await
        } else {
            // res, err = objAPI.HealObject(...): the result is kept when the heal failed
            return obj_api.heal_object(ctx, ObjectRef::new(&task.bucket, &task.object), &task.version_id, task.opts.clone()).await;
        };
        match healed {
            Ok(result) => (result, None),
            Err(error) => (admin_types::HealResultItem::default(), Some(error)),
        }
    }

    // Wait for heal requests and process them
    pub async fn add_worker(&self, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, bg_seq: Option<Arc<HealSequence>>) {
        loop {
            let task = tokio::select! {
                task = async { self.tasks_rx.lock().await.recv().await } => {
                    match task {
                        None => return,
                        Some(task) => task,
                    }
                }
                _ = ctx.cancelled() => {
                    return;
                }
            };

            let (result, error) = Self::run_heal_task(ctx, &obj_api, &task).await;

            if let Some(response_sender) = task.resp_ch.as_ref() {
                let _ = response_sender.send(HealResult { result, err: error }).await;
                continue;
            }

            // when respCh is not set caller is not waiting but we
            // update the relevant metrics for them
            if let Some(bg_seq) = bg_seq.as_ref() {
                match error {
                    None => bg_seq.count_healed(result.type_),
                    Some(_) => bg_seq.count_failed(result.type_),
                }
            }
        }
    }
}

pub fn new_heal_routine() -> HealRoutine {
    let mut workers: usize = std::thread::available_parallelism().map_or(1, std::num::NonZero::get) / 2;

    let env_heal_workers = env::get_value("_S3LITE_HEAL_WORKERS", "");
    if !env_heal_workers.is_empty() {
        match env_heal_workers.parse::<i64>() {
            Err(error) => {
                bug_log_if(&Ctx::default(), anyhow!("invalid _S3LITE_HEAL_WORKERS value: {error}"), &[]);
            }
            Ok(num_healers) => {
                workers = num_healers as usize;
            }
        }
    }

    if workers == 0 {
        workers = 4;
    }

    // unbuffered Go channel approximated by a capacity-1 mpsc channel
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    HealRoutine {
        tasks: sender,
        tasks_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        workers,
    }
}

// healDiskFormat - heals format.json, return value indicates if a
// failure error occurred.
pub async fn heal_disk_format(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
    let res = obj_api.heal_format(ctx, options.dry_run).await;

    // return any error, ignore error returned when disks have
    // already healed.
    match res {
        Err(error) => {
            if error.to_string() != ErasureError::NoHealRequired.to_string() {
                return Err(error);
            }
            Ok(admin_types::HealResultItem::default())
        }
        Ok(res) => Ok(res),
    }
}
