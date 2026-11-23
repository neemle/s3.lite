use s3lite_admin_types as admin_types;
use crate::heal_ports::HealSlots;
use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use crate::cmd::{
    BG_HEALING_UUID, HEAL_FINISHED_STATUS, HEAL_RUNNING_STATUS, HEAL_STOPPED_STATUS, HealResult, HealSequence, HealSource, HealTask,
};
use anyhow::{Error, Result};
use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use tokio::sync::mpsc;

impl HealSequence {
// getScannedItemsCount - returns a count of all scanned items
// getScannedItemsMap - returns map of all scanned items against type
// getHealedItemsMap - returns the map of all healed items against type
// getHealFailedItemsMap - returns map of all items where heal failed against
pub fn count_failed(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.heal_failed_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

pub fn count_scanned(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.scanned_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

pub fn count_healed(&self, heal_type: admin_types::HealItemType) {
        let mut state = self.mutex.write();

        *state.healed_items_map.entry(heal_type).or_insert(0) += 1;
        state.last_heal_activity = Some(utc_now());
    }

// isQuitting - determines if the heal sequence is quitting (due to an
    // external signal)
    pub fn is_quitting(&self) -> bool {
        // select { case <-h.ctx.Done(): true; default: false }
        self.ctx.is_cancelled()
    }

// check if the heal sequence has ended
    pub fn has_ended(&self) -> bool {
        let state = self.mutex.read();
        // background heal never ends
        if self.client_token == BG_HEALING_UUID {
            return false;
        }
        state.end_time.is_some()
    }

// stops the heal sequence - safe to call multiple times.
    pub fn stop(&self) {
        (self.cancel_ctx).cancel();
    }

// Appends the item to the results with the next result index; hands the item back when the results are full.
// pushHealResultItem - pushes a heal result item for consumption in
// The traversal ended: record how it ended.
    pub(crate) fn record_traversal_end(&self, traversal_error: Option<Error>) {
        let mut state = self.mutex.write();
        state.end_time = Some(utc_now());
        // Heal traversal is complete.
        match traversal_error {
            None => {
                // heal traversal succeeded.
                state.current_status.summary = HEAL_FINISHED_STATUS.to_string();
            }
            Some(error) => {
                // heal traversal had an error.
                state.current_status.summary = HEAL_STOPPED_STATUS.to_string();
                state.current_status.failure_detail = error.to_string();
            }
        }
    }

// The sequence was stopped from outside: it finishes, and the traversal's end signal is drained so the traversal
    // go-routine does not leak.
    pub(crate) fn finish_stopped(self: &Arc<Self>) {
        {
            let mut state = self.mutex.write();
            state.end_time = Some(utc_now());
            state.current_status.summary = HEAL_FINISHED_STATUS.to_string();
        }

        let sequence = self.clone();
        tokio::spawn(async move {
            // Eventually the traversal go-routine closes
            // the channel and returns, so this go-routine
            // itself will not leak.
            let mut receiver = sequence.traverse_and_heal_done_ch.rx.lock().await;
            let _ = receiver.recv().await;
        });
    }

// healSequenceStart - this is the top-level background heal
    // routine. It launches another go-routine that actually traverses
    // on-disk data, checks and heals according to the selected
    // settings. This go-routine itself, (1) monitors the traversal
    // routine for completion, and (2) listens for external stop
    // signals. When either event happens, it sets the finish status for
    // the heal-sequence.
    pub async fn heal_sequence_start(self: Arc<Self>, obj_api: Arc<dyn ObjectLayer>) {
        // Set status as running
        {
            let mut state = self.mutex.write();
            state.current_status.summary = HEAL_RUNNING_STATUS.to_string();
            state.current_status.start_time = utc_now();
        }

        {
            let sequence = self.clone();
            tokio::spawn(async move { sequence.traverse_and_heal(obj_api).await });
        }

        let mut receiver = self.traverse_and_heal_done_ch.rx.lock().await;
        tokio::select! {
            outcome = receiver.recv() => {
                // err, ok := <-h.traverseAndHealDoneCh
                // a closed channel without a message cannot happen: the traversal sends its end before it closes
                self.record_traversal_end(outcome.flatten());
            }
            _ = self.ctx.cancelled() => self.finish_stopped(),
        }
    }

// The task that heals the source; a source without options heals with the default settings and a normal scan.
    pub(crate) fn heal_task_for(&self, source: &HealSource) -> HealTask {
        let mut task = HealTask {
            bucket: source.bucket.clone(),
            object: source.object.clone(),
            version_id: source.version_id.clone(),
            opts: self.settings(),
            ..Default::default()
        };
        if let Some(options) = &source.opts {
            task.opts = options.clone();
        } else {
            task.opts.scan_mode = admin_types::HEAL_NORMAL_SCAN;
        }
        task
    }

// Puts the task in the queue without waiting for room or for the result.
    pub(crate) fn try_queue_heal_task(&self, task: HealTask) {
        // Err: task queue is full, no more workers, we shall move on and heal later.
        let _ = self.heal.background_heal_routine().tasks.try_send(task);
    }

// The heal result of a task becomes a result item for the client: failures and quorum loss are described in its detail.
// The task was queued: wait for its response and report it.
pub async fn queue_heal_task(&self, source: HealSource, heal_type: admin_types::HealItemType) -> Result<()> {
        // Send heal request
        let mut task = self.heal_task_for(&source);

        self.count_scanned(heal_type.clone());

        if source.no_wait {
            self.try_queue_heal_task(task);
            // Don't wait for result
            return Ok(());
        }

        // respCh must be set to wait for result.
        // We make it size 1, so a result can always be written
        // even if we aren't listening.
        let (response_sender, response_receiver) = mpsc::channel::<HealResult>(1);
        task.resp_ch = Some(response_sender);
        let routine = self.heal.background_heal_routine();
        tokio::select! {
            _queued = routine.tasks.send(task) => {}
            _ = self.ctx.cancelled() => {
                return Ok(());
            }
        }

        // task queued, now wait for the response.
        self.report_heal_result(heal_type, response_receiver).await
    }

pub(crate) async fn heal_disk_meta(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        // Start healing the config prefix.
        (self.heal_srv_sys_meta(obj_api, SYS_CONFIG_PREFIX))().await
    }

pub async fn heal_items(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        if self.client_token == BG_HEALING_UUID {
            // For background heal do nothing.
            return Ok(());
        }

        if self.bucket.is_empty() { // heal internal meta only during a site-wide heal
            self.heal_disk_meta(obj_api.clone()).await?;
        }

        // Heal buckets and objects
        self.heal_buckets(obj_api).await
    }

// traverseAndHeal - traverses on-disk data and performs healing
    // according to settings. At each "safe" point it also checks if an
    // external quit signal has been received and quits if so. Since the
    // healing traversal may be mutating on-disk data when an external
    // quit signal is received, this routine cannot quit immediately and
    // has to wait until a safe point is reached, such as between scanning
    // two objects.
    pub async fn traverse_and_heal(self: &Arc<Self>, obj_api: Arc<dyn ObjectLayer>) {
        let res = self.heal_items(obj_api).await;
        let sender = self.traverse_and_heal_done_ch.tx.lock().clone();
        if let Some(sender) = sender {
            let _ = sender.send(res.err()).await;
        }
        // xioutil.SafeClose(h.traverseAndHealDoneCh)
        self.traverse_and_heal_done_ch.tx.lock().take();
    }
}
